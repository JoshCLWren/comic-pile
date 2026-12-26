/**
 * Issue #6663 — a short top scrim behind the phone Back control on the
 * winning Rate cover.
 *
 * #6671 placed the existing Back to queue action over the cover at the phone
 * breakpoint. This slice only adds the static, pointer-inert, theme-token
 * scrim behind it: it must not move or recrop the art, intercept taps, cover
 * the rest of the image, or appear on desktop. No new API, route, rating
 * color/label/action, or control — the one existing Back action still opens
 * Queue. Deterministic local fixtures only, including a bright-white cover,
 * so legibility is measured against the worst-case art behind the control.
 */
import { expect, type Locator, type Page } from '@playwright/test'
import { test } from './fixtures'
import { installFixtures } from './rollTransitionFixtures'

const PHONE = { width: 390, height: 844 }
const DESKTOP = { width: 1440, height: 900 }

const BRIGHT_COVER =
  '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600" viewBox="0 0 400 600">' +
  '<rect width="400" height="600" fill="#ffffff"/>' +
  '<text x="200" y="280" text-anchor="middle" font-family="sans-serif" font-size="48" fill="#111111">BRIGHT</text>' +
  '</svg>'

type Box = { x: number; y: number; width: number; height: number }
type Rgb = [number, number, number]

/** Document-space box: a scroll during an interaction must never fake a moving cover. */
async function documentBox(locator: Locator): Promise<Box> {
  return locator.evaluate((element) => {
    const rect = element.getBoundingClientRect()
    return {
      x: Math.round(rect.x + window.scrollX),
      y: Math.round(rect.y + window.scrollY),
      width: Math.round(rect.width),
      height: Math.round(rect.height),
    }
  })
}

function expectContained(inner: Box, outer: Box) {
  expect(inner.x).toBeGreaterThanOrEqual(outer.x)
  expect(inner.y).toBeGreaterThanOrEqual(outer.y)
  expect(inner.x + inner.width).toBeLessThanOrEqual(outer.x + outer.width)
  expect(inner.y + inner.height).toBeLessThanOrEqual(outer.y + outer.height)
}

function parseColor(value: string): Rgb {
  const hex = /^#([0-9a-f]{6})$/i.exec(value.trim())
  if (hex != null) {
    const packed = Number.parseInt(hex[1], 16)
    return [(packed >> 16) & 0xff, (packed >> 8) & 0xff, packed & 0xff]
  }
  const rgb = /rgba?\(\s*(\d+)[,\s]+(\d+)[,\s]+(\d+)/.exec(value)
  if (rgb != null) return [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])]
  throw new Error(`Unsupported color value: ${value}`)
}

function luminance([r, g, b]: Rgb): number {
  const channel = (c: number) => {
    const s = c / 255
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4
  }
  return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

function contrastRatio(a: Rgb, b: Rgb): number {
  const [hi, lo] = luminance(a) >= luminance(b) ? [luminance(a), luminance(b)] : [luminance(b), luminance(a)]
  return (hi + 0.05) / (lo + 0.05)
}

/** Install fixtures with a bright-white winning cover and roll into Rate. */
async function rollIntoRate(page: Page, viewport: { width: number; height: number }) {
  await installFixtures(page, { die: 6, winner: 4, providerCovers: true })
  // Registered after the fixture routes, so the bright cover wins for the
  // winning art: the hardest background the scrim has to make legible.
  await page.context().route('**/a/uploads/**', (route) =>
    route.fulfill({ status: 200, contentType: 'image/svg+xml', body: BRIGHT_COVER }),
  )
  await page.setViewportSize(viewport)
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('main-die-3d')).toBeVisible()
  await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
  await page.getByTestId('main-die-3d').click()
  await expect(page.locator('.roll-rate-stage')).toBeVisible({ timeout: 15000 })
  await expect(page.locator('.roll-cover-flight')).toHaveCount(0)
}

test.describe('Rate phone top scrim (#6663)', () => {
  test('390px bright winning cover shows a legible, tap-through scrim behind the one Back control', async ({
    page,
  }) => {
    await rollIntoRate(page, PHONE)
    expect(page.url()).toMatch(/\/$/)

    const scrim = page.getByTestId('roll-rate-top-scrim')
    const coverBack = page.getByTestId('roll-rate-back-to-queue')
    const art = page.getByTestId('roll-rate-art')

    await expect(art.locator('img').first()).toBeVisible()
    await expect(scrim).toBeVisible()
    await expect(coverBack).toBeVisible()
    // The scrim adds no control: exactly one Back action is still exposed.
    await expect(page.getByRole('button', { name: 'Go to My Comics' })).toHaveCount(1)

    // Static and pointer-inert: theme-token gradient, never a tap target.
    await expect(scrim).toHaveCSS('pointer-events', 'none')
    const backgroundImage = await scrim.evaluate((element) =>
      getComputedStyle(element).backgroundImage,
    )
    expect(backgroundImage).toContain('linear-gradient')

    // Short strip anchored to the very top of the winning cover, behind the
    // whole Back control, and well short of covering the rest of the image.
    const [artBox, scrimBox, controlBox] = await Promise.all([
      documentBox(art),
      documentBox(scrim),
      documentBox(coverBack),
    ])
    expect(scrimBox.x).toBe(artBox.x)
    expect(scrimBox.y).toBe(artBox.y)
    expect(scrimBox.width).toBe(artBox.width)
    expect(scrimBox.height).toBeGreaterThan(controlBox.height)
    expect(scrimBox.height).toBeLessThanOrEqual(artBox.height * 0.25)
    expectContained(controlBox, scrimBox)
    expectContained(controlBox, artBox)

    // A point inside the scrim but outside the control hits through it.
    const hitOutsideControl = await scrim.evaluate((element) => {
      const rect = element.getBoundingClientRect()
      const hit = document.elementFromPoint(rect.right - 8, rect.top + 8)
      return hit?.getAttribute('data-testid') ?? hit?.tagName ?? null
    })
    expect(hitOutsideControl).not.toBe('roll-rate-top-scrim')

    // Legible even on the bright cover: Back text keeps AA contrast against
    // the scrim's theme page token composited at 80% over the white art
    // (the gradient is at/above that strength across the control's zone).
    const contrast = await coverBack.evaluate((element) => {
      const text = getComputedStyle(element).color
      const pageToken = getComputedStyle(document.documentElement)
        .getPropertyValue('--theme-bg-page')
        .trim()
      return { text, pageToken }
    })
    const [pageR, pageG, pageB] = parseColor(contrast.pageToken)
    const overBrightCover: Rgb = [
      Math.round(pageR * 0.8 + 255 * 0.2),
      Math.round(pageG * 0.8 + 255 * 0.2),
      Math.round(pageB * 0.8 + 255 * 0.2),
    ]
    expect(
      contrastRatio(parseColor(contrast.text), overBrightCover),
      'Back text contrast over the top scrim on a bright cover',
    ).toBeGreaterThanOrEqual(4.5)

    // Cover bounds never move when the control is focused or used, and the
    // existing action still opens Queue through the scrim.
    const before = await documentBox(art)
    await coverBack.focus()
    expect(await documentBox(art)).toEqual(before)
    await coverBack.click()
    await expect(page).toHaveURL(/\/queue$/)
    await expect(page.locator('.roll-rate-stage')).toHaveCount(0)
  })

  test('desktop winning Rate renders no top scrim and keeps the header Back control', async ({
    page,
  }) => {
    await rollIntoRate(page, DESKTOP)

    await expect(page.getByTestId('roll-rate-top-scrim')).toBeHidden()
    await expect(page.getByTestId('roll-rate-back-to-queue')).toBeHidden()
    await expect(page.getByTestId('roll-back-to-queue')).toBeVisible()
    await expect(page.getByRole('button', { name: 'Go to My Comics' })).toHaveCount(1)
  })
})
