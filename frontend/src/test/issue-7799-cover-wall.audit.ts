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

/**
 * WCAG AA for the text that sits directly on the wall, in the current
 * appearance mode. Each backed element is measured against the worst cover
 * underneath it: a fully bright one and a fully dark one, each at the wall's
 * 25% strength over the page colour.
 */
async function expectWallTextContrast(page: Page, path: string): Promise<void> {
  const samples = await page.getByRole('main').evaluate(main => {
    const pageColor = getComputedStyle(document.documentElement).getPropertyValue('--theme-bg-page')
    return {
      pageColor,
      texts: Array.from(main.querySelectorAll('.cover-wall-backing'))
        .filter(element => {
          const bounds = element.getBoundingClientRect()
          return bounds.width > 0 && bounds.height > 0
        })
        .map(element => {
          const style = getComputedStyle(element)
          return {
            color: style.color,
            backing: style.backgroundColor,
            label: `${element.tagName.toLowerCase()}: ${(element.textContent ?? '').trim().slice(0, 48)}`,
          }
        }),
    }
  })
  if (path === '/') {
    // Roll's stage owns its own scrim around the die; the shared wall recedes
    // there, so Roll has no backed text to measure.
    return
  }
  expect(samples.texts.length, `wall-backed text on ${path}`).toBeGreaterThan(0)
  const pageBackground = parseColor(samples.pageColor)
  for (const sample of samples.texts) {
    const text = parseColor(sample.color)
    const backing = parseColor(sample.backing)
    expect(backing.a, `backing is painted behind ${sample.label}`).toBeGreaterThan(0)
    for (const [name, cover] of [['bright', WHITE], ['dark', BLACK]] as const) {
      const wall = composite({ ...cover, a: 0.25 }, pageBackground)
      const effective = composite(backing, wall)
      expect(
        contrastRatio(text, effective),
        `AA contrast for ${sample.label} over a ${name} cover on ${path}`,
      ).toBeGreaterThanOrEqual(4.5)
    }
  }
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
  await expectWallPainted(page, '/')
  await expectWallTextContrast(page, '/')

  for (const path of ROUTES) {
    const before = ambientRequests.length
    await page.goto(path)
    await expect(page).toHaveURL(new RegExp(`${path === '/' ? '/$' : `${path}$`}`))
    await expectWallPainted(page, path)
    await expectWallTextContrast(page, path)
    // One document load asks for the shared cover list exactly once.
    expect(ambientRequests.length - before, `ambient reads on ${path}`).toBe(1)
    if (path === '/more') {
      const pause = page.getByRole('main').getByRole('button', { name: 'Pause background art' })
      await pause.click()
      await expect(pause).toHaveAttribute('aria-pressed', 'true')
      await expect(page.getByTestId('app-cover-wall')).toBeVisible()
      await pause.click()
      await expect(pause).toHaveAttribute('aria-pressed', 'false')
    }
  }

  // The backing is a shared theme class, so it must keep AA in Dark as well.
  await page.goto('/queue')
  await page.emulateMedia({ colorScheme: 'dark' })
  await expect(page.locator('html')).toHaveAttribute('data-appearance-mode', 'dark')
  await expectWallPainted(page, '/queue (dark)')
  await expectWallTextContrast(page, '/queue (dark)')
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
