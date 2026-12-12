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
      pageToken: '#eaf3f3',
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
      pageToken: '#eaf3f3',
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
    expect(await readModeState(page)).toMatchObject({ preference: 'light', resolved: 'light', pageToken: '#eaf3f3' })
    expect(await controlContrast(page.getByRole('radio', { name: 'Light' }))).toBeGreaterThanOrEqual(4.5)
    const stored = await page.evaluate((key) => localStorage.getItem(key), APPEARANCE_KEY)
    expect(JSON.parse(stored ?? '')).toEqual({ version: 1, mode: 'light' })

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
    expect(await controlContrast(page.getByRole('radio', { name: 'Dark' }))).toBeGreaterThanOrEqual(4.5)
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

  test('a pending Roll keeps identity, cover and geometry across a mode change', async ({ page }) => {
    const selectedDie = { value: 6 }
    await openRollPage(page, { width: 1280, height: 900 }, selectedDie, { coverUrl: FIXTURE_COVER_URL })

    const offerRequests: string[] = []
    page.on('request', (request) => {
      if (request.url().includes('/roll/offer')) offerRequests.push(`${request.method()} ${request.url()}`)
    })

    const stage = page.getByTestId('roll-stage')
    await expect(stage).toBeVisible()

    await page.locator('#main-die-3d').click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    const stageBoxBefore = await page.getByTestId('roll-workspace').boundingBox()
    expect(stageBoxBefore).toBeTruthy()
    const coverBefore = await page.locator('.roll-rate-art img').first().getAttribute('src')
    expect(coverBefore).toBeTruthy()
    await expect(page.getByText('Stage Comic 1').first()).toBeVisible()
    const offersAfterRoll = offerRequests.length
    expect(offersAfterRoll).toBeGreaterThanOrEqual(1)

    // Changing mode in Settings must not roll again or refetch the offer.
    await page.goto('/settings', { waitUntil: 'domcontentloaded' })
    await page.getByRole('radio', { name: 'Light' }).click()
    await expect.poll(() => readResolved(page)).toBe('light')
    expect(offerRequests.length, 'mode change alone must not refetch the Roll offer').toBe(offersAfterRoll)

    // Returning restores the same pending offer in the new mode.
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    await expect(page.getByText('Stage Comic 1').first()).toBeVisible()
    expect(await page.locator('.roll-rate-art img').first().getAttribute('src')).toBe(coverBefore)

    const stageBoxAfter = await page.getByTestId('roll-workspace').boundingBox()
    expect(stageBoxAfter?.width ?? 0).toBeCloseTo(stageBoxBefore?.width ?? 0, 0)
    expect(stageBoxAfter?.height ?? 0).toBeCloseTo(stageBoxBefore?.height ?? 0, 0)
  })
})
