/**
 * Issue #6639 browser acceptance: Settings chooses System, Light, or Dark
 * and Night Shift applies before first paint in both resolved modes.
 *
 * Covers fresh System defaults following OS changes, explicit-mode
 * stability, legacy/corrupt storage resolution, the Settings radiogroup at
 * 320px/390px/desktop (labels, keyboard focus, no horizontal overflow), and
 * a pending Roll keeping its identity, cover and geometry across a mode
 * change with no offer refetch caused by the change itself.
 */
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures, openRollPage } from './rollStageFixtures'

const OUTPUT_DIRECTORY = join(process.cwd(), 'test-results', 'appearance-6639')
const APPEARANCE_KEY = 'comic-pile-appearance:v1'

type ModeState = {
  preference: string | null
  resolved: string | null
  palette: string | null
  colorScheme: string
  pageToken: string
}

async function readModeState(page: import('@playwright/test').Page): Promise<ModeState> {
  return page.evaluate(() => {
    const root = document.documentElement
    const styles = getComputedStyle(root)
    return {
      preference: root.getAttribute('data-appearance-preference'),
      resolved: root.getAttribute('data-appearance-mode'),
      palette: root.getAttribute('data-appearance-palette'),
      colorScheme: styles.colorScheme,
      pageToken: styles.getPropertyValue('--theme-bg-page').trim().toLowerCase(),
    }
  })
}

async function readResolved(page: import('@playwright/test').Page): Promise<string | null> {
  return page.evaluate(() => document.documentElement.getAttribute('data-appearance-mode'))
}

async function expectNoHorizontalOverflow(page: import('@playwright/test').Page): Promise<void> {
  const overflow = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
  }))
  expect(overflow.scrollWidth, 'appearance controls must not overflow the viewport').toBeLessThanOrEqual(
    overflow.clientWidth + 1,
  )
}

/** Deterministic digest of the rendered cover pixels, independent of its URL. */
async function renderedCoverDigest(
  locator: import('@playwright/test').Locator,
): Promise<string> {
  return locator.evaluate(async (element) => {
    if (!(element instanceof HTMLImageElement)) throw new Error('Expected cover image')
    const image = element
    if (!image.complete) await image.decode()
    const canvas = document.createElement('canvas')
    canvas.width = image.naturalWidth
    canvas.height = image.naturalHeight
    const context = canvas.getContext('2d')
    if (!context) throw new Error('cover canvas has no 2d context')
    context.drawImage(image, 0, 0)
    const pixels = context.getImageData(0, 0, canvas.width, canvas.height).data
    let hash = 2166136261
    for (let index = 0; index < pixels.length; index += 1) {
      hash ^= pixels[index]
      hash = Math.imul(hash, 16777619)
    }
    return `${canvas.width}x${canvas.height}:${(hash >>> 0).toString(16)}`
  })
}

/** A request that could change Roll/issue state or the rendered cover. */
function isRollRelevantRequest(url: string): boolean {
  return (
    url.includes('/api/') ||
    url.includes('/roll/') ||
    url.includes('/issues/') ||
    /\.(png|jpe?g|webp|gif)(\?|$)/i.test(url)
  )
}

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
    return (Math.max(foreground, background) + 0.05) / (Math.min(foreground, background) + 0.05)
  })
}

test.describe('Appearance mode (#6639)', () => {
  test('fresh System follows OS changes and an explicit choice stays stable across reloads', async ({ browser }) => {
    const context = await browser.newContext({ colorScheme: 'light', viewport: { width: 1280, height: 900 } })
    const page = await context.newPage()

    await page.goto('/login', { waitUntil: 'domcontentloaded' })
    await expect.poll(() => readModeState(page)).toMatchObject({
      preference: 'system',
      resolved: 'light',
      pageToken: '#faf3e6',
    })

    await page.emulateMedia({ colorScheme: 'dark' })
    await expect.poll(() => readResolved(page)).toBe('dark')
    expect(await readModeState(page)).toMatchObject({ preference: 'system', pageToken: '#14171d' })

    await page.emulateMedia({ colorScheme: 'light' })
    await expect.poll(() => readResolved(page)).toBe('light')

    // Explicit Light must not move when the OS flips, including after reload.
    await page.evaluate((key) => {
      localStorage.setItem(key, JSON.stringify({ version: 1, mode: 'light' }))
    }, APPEARANCE_KEY)
    await page.emulateMedia({ colorScheme: 'dark' })
    await page.reload({ waitUntil: 'domcontentloaded' })
    await expect.poll(() => readModeState(page)).toMatchObject({
      preference: 'light',
      resolved: 'light',
      pageToken: '#faf3e6',
    })
    await page.emulateMedia({ colorScheme: 'light' })
    expect(await readResolved(page)).toBe('light')

    await context.close()
  })

  test('explicit Dark, legacy dark choice, and corrupt storage resolve safely', async ({ browser }) => {
    const cases = [
      {
        name: 'explicit dark under a light OS',
        colorScheme: 'light' as const,
        init: () => localStorage.setItem('comic-pile-appearance:v1', JSON.stringify({ version: 1, mode: 'dark' })),
        preference: 'dark',
        resolved: 'dark',
        pageToken: '#14171d',
      },
      {
        name: 'legacy ink-gold choice under a light OS',
        colorScheme: 'light' as const,
        init: () => localStorage.setItem('comic-pile-theme', 'ink-gold'),
        preference: 'dark',
        resolved: 'dark',
        pageToken: '#14171d',
      },
      {
        name: 'corrupt versioned record under a dark OS',
        colorScheme: 'dark' as const,
        init: () => localStorage.setItem('comic-pile-appearance:v1', '{broken'),
        preference: 'system',
        resolved: 'dark',
        pageToken: '#14171d',
      },
      {
        name: 'corrupt versioned record falls through to a legacy dark choice',
        colorScheme: 'light' as const,
        init: () => {
          localStorage.setItem('comic-pile-appearance:v1', '{broken')
          localStorage.setItem('comic-pile-theme', 'classic')
        },
        preference: 'dark',
        resolved: 'dark',
        pageToken: '#14171d',
      },
      {
        name: 'unknown future version under a dark OS',
        colorScheme: 'dark' as const,
        init: () =>
          localStorage.setItem('comic-pile-appearance:v1', JSON.stringify({ version: 2, mode: 'light' })),
        preference: 'system',
        resolved: 'dark',
        pageToken: '#14171d',
      },
    ]

    for (const scenario of cases) {
      const context = await browser.newContext({ colorScheme: scenario.colorScheme, viewport: { width: 390, height: 844 } })
      await context.addInitScript(scenario.init)
      const page = await context.newPage()
      await page.goto('/login', { waitUntil: 'domcontentloaded' })
      await expect.poll(() => readModeState(page), scenario.name).toMatchObject({
        preference: scenario.preference,
        resolved: scenario.resolved,
        pageToken: scenario.pageToken,
      })
      await context.close()
    }
  })

  test('Settings appearance control persists, follows the keyboard pattern, and fits narrow widths', async ({ page }) => {
    await mkdir(join(OUTPUT_DIRECTORY, 'screenshots'), { recursive: true })
    await installFixtures(page, { value: 6 })
    await page.setViewportSize({ width: 1280, height: 900 })
    await page.emulateMedia({ colorScheme: 'light' })

    await page.goto('/settings', { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('heading', { name: 'Appearance' })).toBeVisible()
    const group = page.getByRole('radiogroup', { name: 'Appearance' })
    await expect(group).toBeVisible()
    await expect(page.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true')

    await page.getByRole('radio', { name: 'Light' }).click()
    await expect(page.getByRole('radio', { name: 'Light' })).toHaveAttribute('aria-checked', 'true')
    expect(await readModeState(page)).toMatchObject({ preference: 'light', resolved: 'light', pageToken: '#faf3e6' })
    await expect
      .poll(() => controlContrast(page.getByRole('radio', { name: 'Light' })))
      .toBeGreaterThanOrEqual(4.5)
    const stored = await page.evaluate((key) => localStorage.getItem(key), APPEARANCE_KEY)
    expect(JSON.parse(stored ?? '')).toEqual({ version: 1, mode: 'light', palette: 'night-shift' })

    // Reload: the explicit choice is already applied at first paint.
    await page.goto('/settings', { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('radio', { name: 'Light' })).toHaveAttribute('aria-checked', 'true')
    expect(await readResolved(page)).toBe('light')

    // Keyboard: arrows move and select; focus stays on the checked radio.
    await page.getByRole('radio', { name: 'Light' }).focus()
    await page.keyboard.press('ArrowRight')
    await expect(page.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'true')
    await expect(page.getByRole('radio', { name: 'Dark' })).toBeFocused()
    expect(await readResolved(page)).toBe('dark')
    await expect
      .poll(() => controlContrast(page.getByRole('radio', { name: 'Dark' })))
      .toBeGreaterThanOrEqual(4.5)
    await page.keyboard.press('ArrowLeft')
    await expect(page.getByRole('radio', { name: 'Light' })).toHaveAttribute('aria-checked', 'true')
    await page.keyboard.press('Home')
    await expect(page.getByRole('radio', { name: 'System' })).toHaveAttribute('aria-checked', 'true')

    // System follows the OS from the same control, with no reload needed.
    await page.emulateMedia({ colorScheme: 'dark' })
    await expect.poll(() => readResolved(page)).toBe('dark')
    await page.emulateMedia({ colorScheme: 'light' })
    await expect.poll(() => readResolved(page)).toBe('light')

    for (const width of [320, 390]) {
      await page.setViewportSize({ width, height: 844 })
      await page.reload({ waitUntil: 'domcontentloaded' })
      await expect(page.getByRole('radiogroup', { name: 'Appearance' })).toBeVisible()
      await expectNoHorizontalOverflow(page)
      for (const name of ['System', 'Light', 'Dark'] as const) {
        const box = await page.getByRole('radio', { name }).boundingBox()
        expect(box, `${name} radio box at ${width}px`).toBeTruthy()
        expect((box?.x ?? 0) + (box?.width ?? 0), `${name} radio fits ${width}px`).toBeLessThanOrEqual(width + 1)
      }
    }
    await page.screenshot({
      path: join(OUTPUT_DIRECTORY, 'screenshots', 'settings-appearance-390.png'),
      fullPage: true,
      animations: 'disabled',
    })
  })

  test('palette changes independently of mode, migrates mode-only records, and survives reloads', async ({ page }) => {
    await installFixtures(page, { value: 6 })
    await page.setViewportSize({ width: 1280, height: 900 })
    await page.emulateMedia({ colorScheme: 'light' })
    await page.goto('/settings', { waitUntil: 'domcontentloaded' })

    const paletteGroup = page.getByRole('radiogroup', { name: 'Palette' })
    await expect(paletteGroup).toBeVisible()
    await expect(page.getByRole('radio', { name: 'Monokai Pro' })).toHaveAttribute('aria-checked', 'true')

    // A palette change retains the explicit mode.
    await page.getByRole('radio', { name: 'Light' }).click()
    await page.getByRole('radio', { name: 'Newsprint' }).click()
    await expect.poll(() => readModeState(page)).toMatchObject({
      preference: 'light',
      resolved: 'light',
      palette: 'newsprint',
      pageToken: '#eceee8',
    })
    await expect
      .poll(() => controlContrast(page.getByRole('radio', { name: 'Newsprint' })))
      .toBeGreaterThanOrEqual(4.5)
    // A mode change retains the selected palette.
    await page.getByRole('radio', { name: 'Dark' }).click()
    await expect.poll(() => readModeState(page)).toMatchObject({
      preference: 'dark',
      resolved: 'dark',
      palette: 'newsprint',
      pageToken: '#1c1a17',
    })

    // Reload: both independent choices are already applied at first paint.
    await page.reload({ waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('radio', { name: 'Dark' })).toHaveAttribute('aria-checked', 'true')
    await expect(page.getByRole('radio', { name: 'Newsprint' })).toHaveAttribute('aria-checked', 'true')
    await expect.poll(() => readModeState(page)).toMatchObject({
      preference: 'dark',
      resolved: 'dark',
      palette: 'newsprint',
      pageToken: '#1c1a17',
    })
    expect(
      JSON.parse((await page.evaluate((key) => localStorage.getItem(key), APPEARANCE_KEY)) ?? ''),
    ).toEqual({ version: 1, mode: 'dark', palette: 'newsprint' })

    // Keyboard: the palette group follows the same roving radiogroup pattern.
    await page.getByRole('radio', { name: 'Newsprint' }).focus()
    await page.keyboard.press('ArrowLeft')
    await expect(page.getByRole('radio', { name: 'Monokai Pro' })).toHaveAttribute('aria-checked', 'true')
    await expect(page.getByRole('radio', { name: 'Monokai Pro' })).toBeFocused()
    await expect.poll(() => readModeState(page)).toMatchObject({
      preference: 'dark',
      resolved: 'dark',
      palette: 'night-shift',
      pageToken: '#14171d',
    })

    for (const width of [320, 390]) {
      await page.setViewportSize({ width, height: 844 })
      await page.reload({ waitUntil: 'domcontentloaded' })
      await expect(page.getByRole('radiogroup', { name: 'Palette' })).toBeVisible()
      await expectNoHorizontalOverflow(page)
      for (const name of ['Monokai Pro', 'Newsprint'] as const) {
        const box = await page.getByRole('radio', { name }).boundingBox()
        expect(box, `${name} palette box at ${width}px`).toBeTruthy()
        expect((box?.x ?? 0) + (box?.width ?? 0), `${name} palette fits ${width}px`).toBeLessThanOrEqual(
          width + 1,
        )
      }
    }
  })

  test('mode-only and corrupt palette records resolve to the stable default palette', async ({ browser }) => {
    const cases = [
      {
        name: 'mode-only record',
        record: { version: 1, mode: 'dark' },
        preference: 'dark',
        resolved: 'dark',
        pageToken: '#14171d',
      },
      {
        name: 'unknown palette id',
        record: { version: 1, mode: 'light', palette: 'neon' },
        preference: 'light',
        resolved: 'light',
        pageToken: '#faf3e6',
      },
      {
        name: 'non-string palette',
        record: { version: 1, mode: 'dark', palette: 42 },
        preference: 'dark',
        resolved: 'dark',
        pageToken: '#14171d',
      },
    ]

    for (const scenario of cases) {
      const context = await browser.newContext({
        colorScheme: 'dark',
        viewport: { width: 390, height: 844 },
      })
      await context.addInitScript((record) => {
        localStorage.setItem('comic-pile-appearance:v1', JSON.stringify(record))
      }, scenario.record)
      const page = await context.newPage()
      await page.goto('/login', { waitUntil: 'domcontentloaded' })
      await expect.poll(() => readModeState(page), scenario.name).toMatchObject({
        preference: scenario.preference,
        resolved: scenario.resolved,
        palette: 'night-shift',
        pageToken: scenario.pageToken,
      })
      await context.close()
    }
  })

  test('System follows OS changes while keeping the selected palette', async ({ browser }) => {
    const context = await browser.newContext({
      colorScheme: 'light',
      viewport: { width: 1280, height: 900 },
    })
    await context.addInitScript(() => {
      localStorage.setItem(
        'comic-pile-appearance:v1',
        JSON.stringify({ version: 1, mode: 'system', palette: 'newsprint' }),
      )
    })
    const page = await context.newPage()
    await page.goto('/login', { waitUntil: 'domcontentloaded' })
    await expect.poll(() => readModeState(page)).toMatchObject({
      preference: 'system',
      resolved: 'light',
      palette: 'newsprint',
      pageToken: '#eceee8',
    })

    await page.emulateMedia({ colorScheme: 'dark' })
    await expect.poll(() => readModeState(page)).toMatchObject({
      preference: 'system',
      resolved: 'dark',
      palette: 'newsprint',
      pageToken: '#1c1a17',
    })
    await context.close()
  })

  test('a pending Roll keeps identity, cover and geometry across a mode change', async ({ page }) => {
    const selectedDie = { value: 6 }
    await openRollPage(page, { width: 1280, height: 900 }, selectedDie, { coverUrl: FIXTURE_COVER_URL })

    const offerRequests: string[] = []
    const rollRequests: string[] = []
    page.on('request', (request) => {
      if (request.url().includes('/roll/offer')) offerRequests.push(`${request.method()} ${request.url()}`)
      if (isRollRelevantRequest(request.url())) rollRequests.push(`${request.method()} ${request.url()}`)
    })

    const stage = page.getByTestId('roll-stage')
    await expect(stage).toBeVisible()

    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    const stageBoxBefore = await page.getByTestId('roll-workspace').boundingBox()
    expect(stageBoxBefore).toBeTruthy()
    const coverBefore = await page.locator('.roll-rate-art img').first().getAttribute('src')
    expect(coverBefore).toBeTruthy()
    const coverDigestBefore = await renderedCoverDigest(page.locator('.roll-rate-art img').first())
    const issueBefore = await page.getByText('Stage Comic 1').first().textContent()
    const viewBefore = new URL(page.url()).pathname
    const resolvedBefore = await readResolved(page)
    const offersAfterRoll = offerRequests.length
    expect(offersAfterRoll).toBeGreaterThanOrEqual(1)

    // Isolated palette change on the active Roll: no navigation, no API or
    // cover request, and the same issue, offer, view and cover bytes remain.
    const requestsBeforePalette = rollRequests.length
    await page.evaluate((key) => {
      const record = JSON.stringify({ version: 1, mode: 'system', palette: 'newsprint' })
      localStorage.setItem(key, record)
      window.dispatchEvent(new StorageEvent('storage', { key, newValue: record }))
    }, APPEARANCE_KEY)
    await expect
      .poll(() => page.evaluate(() => document.documentElement.getAttribute('data-appearance-palette')))
      .toBe('newsprint')
    await page.waitForTimeout(400)
    expect(rollRequests.slice(requestsBeforePalette), 'palette change alone must not refetch Roll data or art').toEqual([])
    expect(await readResolved(page), 'palette change must not change the resolved mode').toBe(resolvedBefore)
    expect(await page.locator('.roll-rate-art img').first().getAttribute('src')).toBe(coverBefore)
    expect(await renderedCoverDigest(page.locator('.roll-rate-art img').first())).toBe(coverDigestBefore)
    await expect(page.locator('#rating-input')).toBeVisible()
    expect(await page.getByText('Stage Comic 1').first().textContent()).toBe(issueBefore)
    expect(new URL(page.url()).pathname).toBe(viewBefore)

    // Changing mode in Settings must not roll again or refetch the offer.
    await page.goto('/settings', { waitUntil: 'domcontentloaded' })
    await page.getByRole('radio', { name: 'Light' }).click()
    await expect.poll(() => readResolved(page)).toBe('light')
    expect(offerRequests.length, 'mode change alone must not refetch the Roll offer').toBe(offersAfterRoll)

    // Returning restores the same pending offer in the new mode and palette.
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    await expect(page.getByText('Stage Comic 1').first()).toBeVisible()
    expect(await page.locator('.roll-rate-art img').first().getAttribute('src')).toBe(coverBefore)
    expect(await renderedCoverDigest(page.locator('.roll-rate-art img').first())).toBe(coverDigestBefore)

    const stageBoxAfter = await page.getByTestId('roll-workspace').boundingBox()
    expect(stageBoxAfter?.width ?? 0).toBeCloseTo(stageBoxBefore?.width ?? 0, 0)
    expect(stageBoxAfter?.height ?? 0).toBeCloseTo(stageBoxBefore?.height ?? 0, 0)
  })
})
