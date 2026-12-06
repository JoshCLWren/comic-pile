/**
 * Self-contained PNG codec for browser evidence tests.
 *
 * The #6329 acceptance criteria require the rendered browser geometry and the
 * actual image fitting to be measured, so the tests must encode deterministic
 * fixture artwork as a real raster and decode the PNG Chromium paints back.
 * Raster artwork is required: an SVG keeps its own `preserveAspectRatio`, so it
 * re-centres its art inside the viewport and hides an `object-fit: fill` host.
 *
 * Playwright screenshots are 8-bit, non-interlaced PNGs (RGB or RGBA).
 */
import { deflateSync, inflateSync } from 'node:zlib'

/** One decoded pixel sample: `[red, green, blue]`. */
export 

/** Parse a CSS hex colour into its red/green/blue channels. */
export function hexToRgb(hex: string): Rgb {
  const value = hex.replace('#', '')
  return [
    Number.parseInt(value.slice(0, 2), 16),
    Number.parseInt(value.slice(2, 4), 16),
    Number.parseInt(value.slice(4, 6), 16),
  ]
}

/** Parse a CSS `rgb()` / `rgba()` value into its red/green/blue channels. */
export function rgbToHex(rgb: string): string {
  const match = /rgba?\(([^)]+)\)/.exec(rgb)
  if (!match) return '#000000'
  const [r, g, b] = match[1].split(',').map((part) => Number.parseInt(part.trim(), 10))
  return `#${[r, g, b].map((value) => value.toString(16).padStart(2, '0')).join('')}`
}

/** Read one pixel as `[red, green, blue]`, ignoring any alpha channel. */
export function pixelAt(raster: Raster, x: number, y: number): Rgb {
  const index = (y * raster.width + x) * raster.channels
  return [raster.pixels[index], raster.pixels[index + 1], raster.pixels[index + 2]]
}

/** Compare two colours within a tolerance for antialiasing and rounding. */
export function isColorNear(actual: Rgb, expected: Rgb, tolerance: number): boolean {
  return (
    Math.abs(actual[0] - expected[0]) <= tolerance &&
    Math.abs(actual[1] - expected[1]) <= tolerance &&
    Math.abs(actual[2] - expected[2]) <= tolerance
  )
}
