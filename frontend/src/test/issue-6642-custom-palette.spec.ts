/**
 * Issue #6642 browser acceptance: per-mode custom palettes with a reversible,
 * contrast-safe preview.
 *
 * Covers invalid color entry, an inaccessible pairing with a named suggestion,
 * recovery and valid save, independent Light/Dark variants, Cancel/back,
 * single-variant reset, persistence and pre-paint recovery after reload,
 * corrupt preferences, keyboard/focus and containment at 320-390px, and the
 * absence of Roll/Queue refetches or art changes caused by a palette change.
 */
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'
import { FIXTURE_COVER_URL, installFixtures, openRollPage } from './rollStageFixtures'

const APPEARANCE_KEY = 'comic-pile-appearance:v1'
const OUTPUT_DIRECTORY = join(process.cwd(), 'test-results', 'appearance-6642')

const LIGHT_CUSTOM = { paper: '#f5efe0', ink: '#24201d', action: '#8a1f3d', order: '#5a3f8a' }
const DARK_CUSTOM = { paper: '#182521', ink: '#f1f5ea', action: '#e9c77e', order: '#d5c5f3' }

const ROLE_LABELS = {
  paper: 'Paper / background',
  ink: 'Ink / text',
  action: 'Accent / action',
  order: 'Reading-order accent',
} as const

type PaletteColors = Record<keyof typeof ROLE_LABELS, string>

const ROLE_ORDER: Array<keyof typeof ROLE_LABELS> = ['paper', 'ink', 'action', 'order']

interface StoredRecord {
  version: number
  mode: string
  palette: string
  custom?: Partial<Record<'light' | 'dark', PaletteColors>>
}

interface AppearanceState {
  preference: string | null
  resolved: string | null
  palette: string | null
  custom: string | null
  page: string
  ink: string
}

async function readAppearance(page: Page): Promise<AppearanceState> {
  return page.evaluate(() => {
    const root = document.documentElement
    const styles = getComputedStyle(root)
    return {
      preference: root.getAttribute('data-appearance-preference'),
      resolved: root.getAttribute('data-appearance-mode'),
      palette: root.getAttribute('data-appearance-palette'),
      custom: root.getAttribute('data-appearance-custom'),
      page: styles.getPropertyValue('--theme-bg-page').trim().toLowerCase(),
      ink: styles.getPropertyValue('--theme-text-primary').trim().toLowerCase(),
    }
  })
}

async function storedPreference(page: Page): Promise<StoredRecord | null> {
  return page.evaluate((key): StoredRecord | null => JSON.parse(localStorage.getItem(key) ?? 'null'), APPEARANCE_KEY)
}

async function openEditor(page: Page): Promise<void> {
  await page.getByRole('button', { name: 'Customize from preset' }).click()
  await expect(page.getByRole('heading', { name: 'Customize from preset' })).toBeVisible()
}

async function fillVariant(page: Page, colors: PaletteColors): Promise<void> {
  for (const role of ROLE_ORDER) {
    await page.getByLabel(ROLE_LABELS[role], { exact: true }).fill(colors[role])
  }
}

async function expectNoHorizontalOverflow(page: Page): Promise<void> {
  const overflow = await page.evaluate(() => ({
    scrollWidth: document.documentElement.scrollWidth,
    clientWidth: document.documentElement.clientWidth,
  }))
  expect(overflow.scrollWidth, 'appearance controls must not overflow').toBeLessThanOrEqual(
    overflow.clientWidth + 1,
  )
}

/** A request that could change Roll/Queue state or the rendered cover. */
function isDataRequest(url: string): boolean {
  return (
    url.includes('/api/') ||
    url.includes('/roll/') ||
    url.includes('/issues/') ||
    /\.(png|jpe?g|webp|gif)(\?|$)/i.test(url)
  )
}

async function renderedCoverDigest(locator: import('@playwright/test').Locator): Promise<string> {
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

async function applyStoredAppearance(
  page: Page,
  record: StoredRecord,
): Promise<void> {
  await page.evaluate(
    ({ key, value }) => {
      localStorage.setItem(key, JSON.stringify(value))
      window.dispatchEvent(new StorageEvent('storage', { key, newValue: JSON.stringify(value) }))
    },
    { key: APPEARANCE_KEY, value: record },
  )
}

test.describe('Custom palette (#6642)', () => {
  test('invalid color, inaccessible pairing, recovery and valid save persist after reload', async ({ page }) => {
    await installFixtures(page, { value: 6 })
    await page.setViewportSize({ width: 1280, height: 900 })
    await page.emulateMedia({ colorScheme: 'light' })
    await page.goto('/settings', { waitUntil: 'domcontentloaded' })
    await openEditor(page)
    await expect(page.getByRole('radio', { name: 'Light preview' })).toHaveAttribute('aria-checked', 'true')

    // Invalid hex: named field status, no color-only signal, Save blocked.
    await page.getByLabel('Ink / text', { exact: true }).fill('#12')
    await expect(page.getByLabel('Ink / text', { exact: true })).toHaveAttribute('aria-invalid', 'true')
    await expect(page.getByText('Needs a hex color: # followed by six digits.')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Save palette' })).toBeDisabled()

    // Inaccessible text/background pair names the pair and suggests a fix.
    await page.getByLabel('Ink / text', { exact: true }).fill('#888888')
    await page.getByLabel('Paper / background', { exact: true }).fill('#777777')
    await expect(page.getByText('Ink / text on Paper / background')).toBeVisible()
    await expect(page.getByText(/needs 4\.5:1/).first()).toBeVisible()
    await expect(page.getByRole('button', { name: 'Save palette' })).toBeDisabled()

    // Recovery to a readable local copy.
    await fillVariant(page, LIGHT_CUSTOM)
    await expect(page.getByRole('button', { name: 'Save palette' })).toBeEnabled()
    await page.getByRole('button', { name: 'Save palette' }).click()

    expect(await storedPreference(page)).toEqual({
      version: 1,
      mode: 'system',
      palette: 'night-shift',
      custom: { light: LIGHT_CUSTOM },
    })
    expect(await readAppearance(page)).toMatchObject({
      preference: 'system',
      resolved: 'light',
      custom: 'light',
      page: LIGHT_CUSTOM.paper,
      ink: LIGHT_CUSTOM.ink,
    })

    // First paint after reload already carries the custom variant; nothing
    // animates or fades it in from storage.
    await page.reload({ waitUntil: 'domcontentloaded' })
    expect(await readAppearance(page)).toMatchObject({ custom: 'light', page: LIGHT_CUSTOM.paper })
    const motion = await page.evaluate(() => {
      const styles = getComputedStyle(document.documentElement)
      return { transition: styles.transitionDuration, animation: styles.animationName }
    })
    expect(motion.transition).toBe('0s')
    expect(motion.animation).toBe('none')
  })

  test('edits Light and Dark independently and applies the matching variant per mode', async ({ page }) => {
    await installFixtures(page, { value: 6 })
    await page.setViewportSize({ width: 390, height: 844 })
    await page.emulateMedia({ colorScheme: 'light' })
    await page.goto('/settings', { waitUntil: 'domcontentloaded' })
    await openEditor(page)

    await fillVariant(page, LIGHT_CUSTOM)
    await page.getByRole('button', { name: 'Save palette' }).click()
    await page.getByRole('radio', { name: 'Dark preview' }).click()
    await fillVariant(page, DARK_CUSTOM)
    await page.getByRole('button', { name: 'Save palette' }).click()

    expect(await storedPreference(page)).toEqual({
      version: 1,
      mode: 'system',
      palette: 'night-shift',
      custom: { light: LIGHT_CUSTOM, dark: DARK_CUSTOM },
    })
    // Switching the preview variant never changed the application mode.
    expect(await readAppearance(page)).toMatchObject({
      preference: 'system',
      resolved: 'light',
      custom: 'light',
      page: LIGHT_CUSTOM.paper,
    })

    await page.getByRole('radio', { name: 'Dark', exact: true }).click()
    expect(await readAppearance(page)).toMatchObject({
      preference: 'dark',
      resolved: 'dark',
      custom: 'dark',
      page: DARK_CUSTOM.paper,
      ink: DARK_CUSTOM.ink,
    })

    await page.reload({ waitUntil: 'domcontentloaded' })
    expect(await readAppearance(page)).toMatchObject({
      preference: 'dark',
      resolved: 'dark',
      custom: 'dark',
      page: DARK_CUSTOM.paper,
    })
  })

  test('Cancel and leaving the page restore the last persisted choice', async ({ page }) => {
    await installFixtures(page, { value: 6 })
    await page.addInitScript(
      ({ key, record }) => {
        if (localStorage.getItem(key) === null) localStorage.setItem(key, JSON.stringify(record))
      },
      {
        key: APPEARANCE_KEY,
        record: { version: 1, mode: 'system', palette: 'night-shift', custom: { light: LIGHT_CUSTOM } },
      },
    )
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/settings', { waitUntil: 'domcontentloaded' })
    await openEditor(page)

    await page.getByLabel('Paper / background', { exact: true }).fill('#123456')
    await page.getByRole('button', { name: 'Cancel' }).click()
    await openEditor(page)
    await expect(page.getByLabel('Paper / background', { exact: true })).toHaveValue(LIGHT_CUSTOM.paper)
    expect(await storedPreference(page)).toMatchObject({ custom: { light: LIGHT_CUSTOM } })

    // Navigating away unmounts the draft; returning shows the persisted copy.
    await page.goto('/login', { waitUntil: 'domcontentloaded' })
    await page.goto('/settings', { waitUntil: 'domcontentloaded' })
    await openEditor(page)
    await expect(page.getByLabel('Paper / background', { exact: true })).toHaveValue(LIGHT_CUSTOM.paper)
  })

  test('Reset restores only the edited variant to its source preset', async ({ page }) => {
    await installFixtures(page, { value: 6 })
    await page.addInitScript(
      ({ key, record }) => {
        if (localStorage.getItem(key) === null) localStorage.setItem(key, JSON.stringify(record))
      },
      {
        key: APPEARANCE_KEY,
        record: {
          version: 1,
          mode: 'system',
          palette: 'night-shift',
          custom: { light: LIGHT_CUSTOM, dark: DARK_CUSTOM },
        },
      },
    )
    await page.setViewportSize({ width: 1280, height: 900 })
    await page.emulateMedia({ colorScheme: 'light' })
    await page.goto('/settings', { waitUntil: 'domcontentloaded' })
    await openEditor(page)

    await page.getByRole('button', { name: 'Reset to preset' }).click()
    await expect(page.getByLabel('Paper / background', { exact: true })).toHaveValue('#faf3e6')
    await page.getByRole('button', { name: 'Save palette' }).click()

    expect(await storedPreference(page)).toEqual({
      version: 1,
      mode: 'system',
      palette: 'night-shift',
      custom: { dark: DARK_CUSTOM },
    })
    expect((await readAppearance(page)).custom).toBeNull()

    // The other variant is untouched and still applies when its mode resolves.
    await page.getByRole('radio', { name: 'Dark', exact: true }).click()
    expect(await readAppearance(page)).toMatchObject({ custom: 'dark', page: DARK_CUSTOM.paper })
  })

  test('corrupt or malformed custom preferences fall back to the preset', async ({ browser }) => {
    const cases = [
      {
        name: 'malformed custom roles',
        raw: JSON.stringify({ version: 1, mode: 'dark', palette: 'newsprint', custom: { dark: { paper: 'nope', ink: '#fff', action: '#fff', order: '#fff' } } }),
        expected: { preference: 'dark', resolved: 'dark', palette: 'newsprint', custom: null, page: '#1c1a17' },
      },
      {
        name: 'corrupt JSON',
        raw: '{broken',
        expected: { preference: 'system', resolved: 'dark', palette: 'night-shift', custom: null, page: '#14171d' },
      },
      {
        name: 'unknown variant keys',
        raw: JSON.stringify({ version: 1, mode: 'light', custom: { sepia: { paper: '#fff', ink: '#000', action: '#000', order: '#000' } } }),
        expected: { preference: 'light', resolved: 'light', palette: 'night-shift', custom: null, page: '#faf3e6' },
      },
    ]

    for (const scenario of cases) {
      const context = await browser.newContext({ colorScheme: 'dark', viewport: { width: 390, height: 844 } })
      await context.addInitScript(
        ({ key, raw }) => {
          localStorage.setItem(key, raw)
        },
        { key: APPEARANCE_KEY, raw: scenario.raw },
      )
      const page = await context.newPage()
      await page.goto('/login', { waitUntil: 'domcontentloaded' })
      await expect.poll(() => readAppearance(page), { message: scenario.name }).toMatchObject(scenario.expected)
      await context.close()
    }
  })

  test('keyboard focus and text status stay usable at desktop and 320-390px', async ({ page }) => {
    await mkdir(join(OUTPUT_DIRECTORY, 'screenshots'), { recursive: true })
    await installFixtures(page, { value: 6 })
    for (const width of [1280, 390, 320]) {
      await page.setViewportSize({ width, height: width === 1280 ? 900 : 844 })
      await page.goto('/settings', { waitUntil: 'domcontentloaded' })
      await openEditor(page)
      await expectNoHorizontalOverflow(page)

      await page.getByLabel('Paper / background', { exact: true }).focus()
      await expect(page.getByLabel('Paper / background', { exact: true })).toBeFocused()
      await page.keyboard.press('Tab')
      await expect(page.getByLabel('Ink / text', { exact: true })).toBeFocused()
      await page.keyboard.press('Tab')
      await expect(page.getByLabel('Accent / action', { exact: true })).toBeFocused()

      await page.getByLabel('Ink / text', { exact: true }).fill('#12')
      await expect(page.getByText('Needs a hex color: # followed by six digits.')).toBeVisible()
      await expect(page.getByRole('button', { name: 'Save palette' })).toBeDisabled()
      const focusShadow = await page
        .getByLabel('Ink / text', { exact: true })
        .evaluate((element) => getComputedStyle(element).boxShadow)
      expect(focusShadow, 'focused control must expose a visible ring').not.toBe('none')

      if (width === 320) {
        await page.screenshot({
          path: join(OUTPUT_DIRECTORY, 'screenshots', 'custom-palette-320.png'),
          fullPage: true,
          animations: 'disabled',
        })
      }
    }
  })

  test('a pending Roll keeps its offer and cover pixels across a custom palette change', async ({ page }) => {
    await openRollPage(page, { width: 1280, height: 900 }, { value: 6 }, { coverUrl: FIXTURE_COVER_URL })
    const dataRequests: string[] = []
    const offerRequests: string[] = []
    page.on('request', (request) => {
      if (isDataRequest(request.url())) dataRequests.push(request.url())
      if (request.url().includes('/roll/offer')) offerRequests.push(request.url())
    })

    await page.locator('#main-die-3d').click()
    await page.getByRole('button', { name: 'Read it', exact: true }).click()
    await expect(page.locator('#rating-input')).toBeVisible({ timeout: 15000 })
    const cover = page.locator('.roll-rate-art img').first()
    const coverBefore = await cover.getAttribute('src')
    const digestBefore = await renderedCoverDigest(cover)
    const issueBefore = await page.getByText('Stage Comic 1').first().textContent()
    const pathBefore = new URL(page.url()).pathname
    const offersBefore = offerRequests.length

    const requestsBefore = dataRequests.length
    await applyStoredAppearance(page, {
      version: 1,
      mode: 'system',
      palette: 'night-shift',
      custom: { light: LIGHT_CUSTOM },
    })
    await expect
      .poll(() => page.evaluate(() => document.documentElement.getAttribute('data-appearance-custom')))
      .toBe('light')
    await page.waitForTimeout(400)

    expect(dataRequests.slice(requestsBefore), 'palette change alone must not refetch data or art').toEqual([])
    expect(offerRequests.length).toBe(offersBefore)
    expect(await cover.getAttribute('src')).toBe(coverBefore)
    expect(await renderedCoverDigest(cover)).toBe(digestBefore)
    expect(await page.getByText('Stage Comic 1').first().textContent()).toBe(issueBefore)
    expect(new URL(page.url()).pathname).toBe(pathBefore)
    await expect(page.locator('#rating-input')).toBeVisible()
  })

  test('a custom palette change does not refetch Queue data', async ({ page }) => {
    await installFixtures(page, { value: 6 })
    await page.setViewportSize({ width: 390, height: 844 })
    await page.goto('/queue', { waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('heading', { name: 'My Comics', exact: true })).toBeVisible()
    await page.waitForTimeout(500)

    const dataRequests: string[] = []
    page.on('request', (request) => {
      if (isDataRequest(request.url())) dataRequests.push(request.url())
    })
    await applyStoredAppearance(page, {
      version: 1,
      mode: 'dark',
      palette: 'newsprint',
      custom: { dark: DARK_CUSTOM },
    })
    await expect
      .poll(() => page.evaluate(() => document.documentElement.getAttribute('data-appearance-custom')))
      .toBe('dark')
    await page.waitForTimeout(400)

    expect(dataRequests, 'palette change alone must not refetch Queue data').toEqual([])
    expect(await readAppearance(page)).toMatchObject({ resolved: 'dark', custom: 'dark', page: DARK_CUSTOM.paper })
  })
})
