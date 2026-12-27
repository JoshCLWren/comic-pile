/**
 * Issue #7799: one shared comic-cover wall behind every signed-in page.
 *
 * The audit walks the main authenticated routes at both recorded viewports and
 * proves, on the real screen, that the shell-owned wall is painted at the
 * lowest layer, stays pointer-inert, keeps the art at a readable strength, and
 * keeps page controls clickable. A client-side walk then proves navigation
 * reuses the same wall node and the same cached cover list instead of
 * remounting or requesting covers per page.
 */
import type { Page } from '@playwright/test'
import { expect, test } from './fixtures'

declare global {
  interface Window {
    __coverWall?: Element | null
  }
}

const COVER_POOL = Array.from({ length: 24 }, (_, index) => ({
  issue_id: 900 + index,
  issue_number: String(index + 1),
  image_url: `https://covers.example.test/7799/${index + 1}.svg`,
}))

const ROUTES = [
  '/',
  '/queue',
  '/reading-lists',
  '/history',
  '/reader-stats',
  '/creators',
  '/search',
  '/more',
  '/settings',
  '/whats-new',
  '/glossary',
] as const

/**
 * Each mock cover carries a dark block, a bright block and a saturated block,
 * so a wash that is too strong hides real art and one that is too weak leaves
 * text unreadable over both extremes.
 */
function coverSvg(index: number): string {
  const hue = (index * 41) % 360
  return `<svg xmlns="http://www.w3.org/2000/svg" width="160" height="240" viewBox="0 0 160 240">` +
    `<rect width="160" height="240" fill="hsl(${hue} 55% 40%)"/>` +
    `<rect width="160" height="80" fill="#050505"/>` +
    `<rect y="80" width="160" height="80" fill="#fdfdfd"/>` +
    `<text x="16" y="200" font-size="40" fill="white">${index}</text></svg>`
}

interface Rgba {
  r: number
  g: number
  b: number
  a: number
}

/** Read a computed `rgb()`/`rgba()` colour, a `color(srgb ...)` value, or a `#rgb`/`#rrggbb` token. */
function parseColor(value: string): Rgba {
  const text = value.trim()
  const hex = text.match(/^#([\da-f]{3}|[\da-f]{6})$/i)
  if (hex) {
    const digits = hex[1].length === 3 ? hex[1].split('').map(digit => digit + digit).join('') : hex[1]
    return {
      r: parseInt(digits.slice(0, 2), 16),
      g: parseInt(digits.slice(2, 4), 16),
      b: parseInt(digits.slice(4, 6), 16),
      a: 1,
    }
  }
  // Chromium serialises `color-mix(in srgb, …)` as `color(srgb r g b / a)`
  // with 0–1 channels, not as legacy `rgba()`.
  const srgb = text.match(/^color\(srgb\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)(?:\s*\/\s*([\d.]+))?\)$/)
  if (srgb) {
    return {
      r: Number(srgb[1]) * 255,
      g: Number(srgb[2]) * 255,
      b: Number(srgb[3]) * 255,
      a: srgb[4] === undefined ? 1 : Number(srgb[4]),
    }
  }
  const channels = text.match(/[\d.]+/g)?.map(Number) ?? []
  if (channels.length < 3) throw new Error(`Unsupported colour: ${value}`)
  return { r: channels[0], g: channels[1], b: channels[2], a: channels[3] ?? 1 }
}

/** WCAG relative luminance of an opaque colour. */
function luminance({ r, g, b }: Rgba): number {
  const [red, green, blue] = [r, g, b].map(channel => {
    const value = channel / 255
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * red + 0.7152 * green + 0.0722 * blue
}

function contrastRatio(foreground: Rgba, background: Rgba): number {
  const [lighter, darker] = [luminance(foreground), luminance(background)].sort((left, right) => right - left)
  return (lighter + 0.05) / (darker + 0.05)
}

/** `top` composited over an opaque `bottom`. */
function composite(top: Rgba, bottom: Rgba): Rgba {
  return {
    r: top.r * top.a + bottom.r * (1 - top.a),
    g: top.g * top.a + bottom.g * (1 - top.a),
    b: top.b * top.a + bottom.b * (1 - top.a),
    a: 1,
  }
}

const WHITE: Rgba = { r: 255, g: 255, b: 255, a: 1 }
const BLACK: Rgba = { r: 0, g: 0, b: 0, a: 1 }

async function expectWallPainted(page: Page, path: string): Promise<void> {
  const wall = page.getByTestId('app-cover-wall')
  await expect(wall).toBeVisible()
  await expect(wall).toHaveAttribute('aria-hidden', 'true')
  await expect(wall).toHaveCSS('position', 'fixed')
  await expect(wall).toHaveCSS('pointer-events', 'none')
  // Lowest layer: the shell owns a negative stacking index behind all content.
  expect(await wall.evaluate(element => Number(getComputedStyle(element).zIndex))).toBeLessThan(0)

  const canvas = wall.getByTestId('ambient-cover-canvas')
  await expect(canvas).toHaveAttribute('data-state', 'ready')
  await expect(canvas).toHaveAttribute('aria-hidden', 'true')
  await expect(canvas).toHaveCSS('pointer-events', 'none')
  await expect(canvas.getByTestId('ambient-cover-tile').first()).toBeVisible()
  // Painted, not merely mounted: at least one tile image decoded real pixels.
  await expect.poll(() => canvas.locator('img').evaluateAll(images =>
    images.filter(image => image instanceof HTMLImageElement && image.complete && image.naturalWidth > 0).length,
  )).toBeGreaterThan(0)

  // Art strength: the shared wall is one even page wash, not the Roll radial.
  // Covers must show at 20% or more at both the centre and the corner; with a
  // single flat wash both points read the same computed colour.
  const scrimPaint = await canvas.getByTestId('ambient-cover-scrim').evaluate(element => {
    const style = getComputedStyle(element)
    return { backgroundImage: style.backgroundImage, backgroundColor: style.backgroundColor }
  })
  expect(scrimPaint.backgroundImage, `even wash on ${path}: no radial fade`).toBe('none')
  const wash = parseColor(scrimPaint.backgroundColor)
  for (const point of ['centre', 'corner'] as const) {
    expect(1 - wash.a, `covers show at 20%+ at the ${point} of ${path}`).toBeGreaterThanOrEqual(0.2)
  }

  const bounds = await wall.boundingBox()
  const viewport = page.viewportSize()
  if (!bounds || !viewport) throw new Error('Missing cover-wall or viewport bounds')
  expect(bounds.x).toBe(0)
  expect(bounds.y).toBe(0)
  expect(bounds.width).toBe(viewport.width)
  expect(bounds.height).toBe(viewport.height)
  // The wall is shell chrome, never inside the page's main content.
  expect(await wall.evaluate(element => element.closest('main'))).toBeNull()
}

interface PaintedLayer {
  background: string
  backgroundImage: string
}

interface TextSample {
  color: string
  opacity: number
  /** Nearest ancestor first; each layer paints over the one behind it. */
  layers: PaintedLayer[]
  label: string
}

/** Every colour token a computed `background-image` can paint, in source order. */
function imageTokens(value: string): Rgba[] {
  if (!value || value === 'none') return []
  const tokens = value.match(/rgba?\([^)]*\)|color\(srgb[^)]*\)|#[0-9a-f]{3,8}|transparent/gi) ?? []
  return tokens.map(token => token.toLowerCase() === 'transparent'
    ? { r: 0, g: 0, b: 0, a: 0 }
    : parseColor(token))
}

/**
 * Readability of every visible text element in `main`, in the current
 * appearance mode, over the shared wall:
 *
 * 1. The ancestor background stack must back the text. The shared
 *    `.cover-wall-backing` paints the page colour at 90%, and opaque cards and
 *    panels paint more, so text drawn on the bare art is the only failure.
 *    (WCAG AA alone cannot catch this: washed art at 25% can still leave a
 *    primary text colour above 4.5:1, while the art rotates under it.)
 * 2. Text is measured against the worst cover underneath it: a fully bright
 *    one and a fully dark one, each at the wall's measured strength over the
 *    page colour. Each ancestor's painted background (and any gradient stops)
 *    is composited over that wall, so text on a card is measured on the card
 *    while text on bare art is measured on the art.
 *
 * Disabled controls are exempt.
 */
async function expectWallTextContrast(page: Page, route: string, mode: 'light' | 'dark' = 'light'): Promise<void> {
  const path = mode === 'light' ? route : `${route} (${mode})`
  const samples = await page.getByRole('main').evaluate(main => {
    const pageColor = getComputedStyle(document.documentElement).getPropertyValue('--theme-bg-page')
    const scrim = document.querySelector('[data-testid="ambient-cover-scrim"]')
    const scrimColor = scrim ? getComputedStyle(scrim).backgroundColor : ''

    const isVisible = (element: Element): boolean => {
      const bounds = element.getBoundingClientRect()
      if (bounds.width <= 1 || bounds.height <= 1) return false
      for (let node: Element | null = element; node; node = node.parentElement) {
        const style = getComputedStyle(node)
        if (style.display === 'none' || style.visibility === 'hidden' || Number(style.opacity) === 0) return false
      }
      return true
    }

    const texts: TextSample[] = []
    for (const element of Array.from(main.querySelectorAll('*'))) {
      if (!(element instanceof HTMLElement)) continue
      const ownText = Array.from(element.childNodes).some(node =>
        node.nodeType === Node.TEXT_NODE && (node.textContent ?? '').trim() !== '')
      if (!ownText) continue
      // Exempt controls that cannot be operated, and text that is painted
      // invisibly (transparent colour, zero font size, clipped to nothing).
      if (element.closest('[disabled], [aria-disabled="true"]')) continue
      if (!isVisible(element)) continue
      const style = getComputedStyle(element)
      if (parseFloat(style.fontSize) === 0) continue

      const layers: PaintedLayer[] = []
      let opacity = 1
      for (let node: HTMLElement | null = element; node; node = node.parentElement) {
        const nodeStyle = getComputedStyle(node)
        opacity *= Number(nodeStyle.opacity)
        layers.push({
          background: nodeStyle.backgroundColor,
          backgroundImage: nodeStyle.backgroundImage,
        })
        // `main` is the last content layer: body's colour is the canvas behind
        // the fixed wall, so it is never composited over it.
        if (node === main) break
      }
      const testId = element.closest('[data-testid]')?.getAttribute('data-testid')
      texts.push({
        color: style.color,
        opacity,
        layers,
        label: `${element.tagName.toLowerCase()}${testId ? `[${testId}]` : ''}: ${(element.textContent ?? '').trim().slice(0, 48)}`,
      })
    }
    return {
      pageColor,
      scrimColor,
      backed: main.querySelectorAll('.cover-wall-backing, .reading-surface').length,
      texts,
    }
  })

  // The wall's real strength comes from its own scrim, not a copied constant.
  const wash = parseColor(samples.scrimColor)
  const coverStrength = 1 - wash.a
  expect(coverStrength, `wall art strength on ${path}`).toBeGreaterThan(0)
  const pageBackground = parseColor(samples.pageColor)

  // Prior contract kept: every page that used to be measured still renders at
  // least one element carrying a shared wall backing/reading-surface class.
  if (route !== '/') expect(samples.backed, `wall-backed text on ${path}`).toBeGreaterThan(0)
  expect(samples.texts.length, `visible text in main on ${path}`).toBeGreaterThan(0)

  /** Every background the text could sit on: ancestor layers over one cover. */
  const backgrounds = (sample: TextSample, wall: Rgba): Rgba[] => {
    let candidates = [wall]
    for (const layer of [...sample.layers].reverse()) {
      const background = parseColor(layer.background)
      const painted = candidates.map(base => composite(background, base))
      const stops = imageTokens(layer.backgroundImage)
      candidates = stops.length > 0
        ? [...painted, ...painted.flatMap(base => stops.map(stop => composite(stop, base)))]
        : painted
    }
    return candidates
  }

  /** Opacity of the ancestor background stack alone, ignoring the wall. */
  const backingAlpha = (sample: TextSample): number => {
    let alpha = 0
    for (const layer of [...sample.layers].reverse()) {
      const background = parseColor(layer.background)
      alpha = background.a + alpha * (1 - background.a)
      for (const stop of imageTokens(layer.backgroundImage)) alpha = Math.max(alpha, stop.a + alpha * (1 - stop.a))
    }
    return alpha
  }

  const violations: string[] = []
  for (const sample of samples.texts) {
    // 0.9 is the shared backing's own paint: the page colour at 90%.
    if (backingAlpha(sample) < 0.9) {
      violations.push(`${sample.label} sits on the wall without a page-coloured backing`)
    }

    const color = parseColor(sample.color)
    const text = { ...color, a: color.a * sample.opacity }
    if (text.a === 0) continue
    for (const [name, cover] of [['bright', WHITE], ['dark', BLACK]] as const) {
      const wall = composite({ ...cover, a: coverStrength }, pageBackground)
      for (const base of backgrounds(sample, wall)) {
        const ratio = contrastRatio(composite(text, base), base)
        if (ratio < 4.5) violations.push(`${sample.label} over ${name} cover: ${ratio.toFixed(2)}:1`)
      }
    }
  }
  expect([...new Set(violations)].sort(), `cover-wall readability on ${path}`).toEqual([])
}

test('the shared cover wall follows every signed-in route without blocking it', async ({
  authenticatedPage: page,
}) => {
  const ambientRequests: string[] = []
  page.on('request', request => {
    if (new URL(request.url()).pathname === '/api/v2/ambientCovers') ambientRequests.push(request.url())
  })
  await page.route('**/api/v2/ambientCovers**', route => route.fulfill({
    json: { items: COVER_POOL, next_page_token: null },
  }))
  await page.route('https://covers.example.test/7799/**', route => {
    const index = Number(new URL(route.request().url()).pathname.split('/').pop()?.split('.')[0] ?? '1')
    return route.fulfill({ contentType: 'image/svg+xml', body: coverSvg(index) })
  })

  // Start from a fresh document so the fixtures above answer the wall's first read.
  await page.reload()
  await page.waitForLoadState('networkidle')
  await expectWallPainted(page, '/')
  await expectWallTextContrast(page, '/')

  // Every route is measured in both appearance modes: the backing is a shared
  // theme class, so AA must hold for Light text on Light and Dark text on Dark.
  const walkRoutes = async (mode: 'light' | 'dark') => {
    await page.emulateMedia({ colorScheme: mode })
    await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', mode)
    for (const path of ROUTES) {
      const before = ambientRequests.length
      await page.goto(path)
      await page.waitForLoadState('networkidle')
      await expect(page).toHaveURL(new RegExp(`${path === '/' ? '/$' : `${path}$`}`))
      await expectWallPainted(page, `${path} (${mode})`)
      await expectWallTextContrast(page, path, mode)
      // One document load asks for the shared cover list exactly once.
      expect(ambientRequests.length - before, `ambient reads on ${path} (${mode})`).toBe(1)
      if (path === '/more') {
        const pause = page.getByRole('main').getByRole('button', { name: 'Pause background art' })
        await pause.click()
        await expect(pause).toHaveAttribute('aria-pressed', 'true')
        await expect(page.getByTestId('app-cover-wall')).toBeVisible()
        await pause.click()
        await expect(pause).toHaveAttribute('aria-pressed', 'false')
      }
    }
  }
  await walkRoutes('light')
  await walkRoutes('dark')
  await page.emulateMedia({ colorScheme: 'light' })
  await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', 'light')

  // Client-side navigation must reuse the same wall node and cover cache.
  await page.goto('/queue')
  await expectWallPainted(page, '/queue')
  await page.evaluate(() => {
    window.__coverWall = document.querySelector('[data-testid="app-cover-wall"]')
  })
  const requestsBeforeWalk = ambientRequests.length
  await page.locator('a[href="/history"]:visible').first().click()
  await expect(page).toHaveURL(/\/history$/)
  await expectWallPainted(page, '/history')
  await page.locator('a[href="/reader-stats"]:visible').first().click()
  await expect(page).toHaveURL(/\/reader-stats$/)
  await expectWallPainted(page, '/reader-stats')
  expect(await page.evaluate(() =>
    window.__coverWall === document.querySelector('[data-testid="app-cover-wall"]'),
  )).toBe(true)
  expect(ambientRequests.length).toBe(requestsBeforeWalk)
})
