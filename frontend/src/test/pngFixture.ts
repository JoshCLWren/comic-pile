/**
 * Self-contained PNG codec for browser evidence tests.
 *
 * The #6329 acceptance criteria require the rendered browser geometry and the
 * actual image fitting to be measured, so these tests must encode deterministic
 * fixture artwork as a real raster and decode the PNG Chromium paints back.
 * Raster artwork is required: an SVG keeps its own `preserveAspectRatio`, so it
 * re-centres its art inside the viewport and hides an `object-fit: fill` host.
 *
 * Playwright screenshots are 8-bit, non-interlaced PNGs (RGB or RGBA).
 */
import { deflateSync, inflateSync } from 'node:zlib'

/** One decoded pixel sample: `[red, green, blue]`. */
export type Rgb = [number, number, number]

/** A decoded, un-filtered PNG raster. */
export interface Raster {
  width: number
  height: number
  /** Bytes per pixel: 3 for RGB, 4 for RGBA. */
  channels: number
  pixels: Buffer
}

function crc32(buffer: Buffer): number {
  let crc = 0xffffffff
  for (const byte of buffer) {
    crc ^= byte
    for (let bit = 0; bit < 8; bit += 1) {
      crc = crc & 1 ? (crc >>> 1) ^ 0xedb88320 : crc >>> 1
    }
  }
  return (crc ^ 0xffffffff) >>> 0
}

function pngChunk(type: string, data: Buffer): Buffer {
  const length = Buffer.alloc(4)
  length.writeUInt32BE(data.length, 0)
  const typeBuffer = Buffer.from(type, 'ascii')
  const crc = Buffer.alloc(4)
  crc.writeUInt32BE(crc32(Buffer.concat([typeBuffer, data])), 0)
  return Buffer.concat([length, typeBuffer, data, crc])
}

function pngDataUrl(color: Rgb, width: number, height: number): string {
  const ihdr = Buffer.alloc(13)
  ihdr.writeUInt32BE(width, 0)
  ihdr.writeUInt32BE(height, 4)
  ihdr[8] = 8 // bit depth
  ihdr[9] = 2 // colour type: truecolour RGB
  const scanline = Buffer.alloc(1 + width * 3)
  for (let x = 0; x < width; x += 1) {
    scanline[1 + x * 3] = color[0]
    scanline[1 + x * 3 + 1] = color[1]
    scanline[1 + x * 3 + 2] = color[2]
  }
  const raw = Buffer.concat(Array.from({ length: height }, () => scanline))
  const png = Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', deflateSync(raw)),
    pngChunk('IEND', Buffer.alloc(0)),
  ])
  return `data:image/png;base64,${png.toString('base64')}`
}

interface Raster {
  width: number
  height: number
  channels: number
  pixels: Buffer
}

function paethPredictor(a: number, b: number, c: number): number {
  const p = a + b - c
  const pa = Math.abs(p - a)
  const pb = Math.abs(p - b)
  const pc = Math.abs(p - c)
  if (pa <= pb && pa <= pc) return a
  if (pb <= pc) return b
  return c
}

function decodePng(buffer: Buffer): Raster {
  const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a])
  if (buffer.length < 8 || buffer.subarray(0, 8).compare(signature) !== 0) {
    throw new Error('Playwright did not return a PNG')
  }
  let offset = 8
  let width = 0
  let height = 0
  let channels = 0
  const compressed: Buffer[] = []
  while (offset + 8 <= buffer.length) {
    const length = buffer.readUInt32BE(offset)
    const type = buffer.toString('ascii', offset + 4, offset + 8)
    const chunk = buffer.subarray(offset + 8, offset + 8 + length)
    if (type === 'IHDR') {
      width = chunk.readUInt32BE(0)
      height = chunk.readUInt32BE(4)
      const bitDepth = chunk[8]
      const colorType = chunk[9]
      if (bitDepth !== 8) throw new Error(`unsupported PNG bit depth ${bitDepth}`)
      if (colorType !== 6 && colorType !== 2) {
        throw new Error(`unsupported PNG color type ${colorType}`)
      }
      if (chunk[12] !== 0) throw new Error('interlaced PNG not supported')
      channels = colorType === 6 ? 4 : 3
    } else if (type === 'IDAT') {
      compressed.push(Buffer.from(chunk))
    } else if (type === 'IEND') {
      break
    }
    offset += 12 + length
  }
  if (width === 0 || height === 0 || channels === 0) throw new Error('PNG carries no size')

  const raw = inflateSync(Buffer.concat(compressed))
  const lineWidth = width * channels
  const pixels = Buffer.alloc(lineWidth * height)
  let cursor = 0
  let previous = Buffer.alloc(lineWidth)
  for (let y = 0; y < height; y += 1) {
    const filter = raw[cursor]
    cursor += 1
    const line = raw.subarray(cursor, cursor + lineWidth)
    cursor += lineWidth
    const current = Buffer.alloc(lineWidth)
    for (let x = 0; x < lineWidth; x += 1) {
      const left = x >= channels ? current[x - channels] : 0
      const up = previous[x]
      const upLeft = x >= channels ? previous[x - channels] : 0
      const value = line[x]
      if (filter === 0) current[x] = value
      else if (filter === 1) current[x] = (value + left) & 0xff
      else if (filter === 2) current[x] = (value + up) & 0xff
      else if (filter === 3) current[x] = (value + ((left + up) >> 1)) & 0xff
      else if (filter === 4) current[x] = (value + paethPredictor(left, up, upLeft)) & 0xff
      else throw new Error(`unsupported PNG filter ${filter}`)
    }
    current.copy(pixels, y * lineWidth)
    previous = current
  }
  return { width, height, channels, pixels }
}

type Rgb = [number, number, number]

function pixelAt(raster: Raster, x: number, y: number): Rgb {
  const index = (y * raster.width + x) * raster.channels
  return [raster.pixels[index], raster.pixels[index + 1], raster.pixels[index + 2]]
}

function hexToRgb(hex: string): Rgb {
  const value = hex.replace('#', '')
  return [
    Number.parseInt(value.slice(0, 2), 16),
    Number.parseInt(value.slice(2, 4), 16),
    Number.parseInt(value.slice(4, 6), 16),
  ]
}

function rgbToHex(rgb: string): string {
  const match = /rgba?\(([^)]+)\)/.exec(rgb)
  if (!match) return '#000000'
  const [r, g, b] = match[1].split(',').map((part) => Number.parseInt(part.trim(), 10))
  return `#${[r, g, b].map((value) => value.toString(16).padStart(2, '0')).join('')}`
}

function isColorNear(actual: Rgb, expected: Rgb, tolerance: number): boolean {
  return (
    Math.abs(actual[0] - expected[0]) <= tolerance &&
    Math.abs(actual[1] - expected[1]) <= tolerance &&
    Math.abs(actual[2] - expected[2]) <= tolerance
  )
}

/** The summary column's own height, used to prove the strip ignores it. */
async function measureSummaryHeight(page: Page): Promise<number> {
  return page.evaluate(() => {
    const summary = document.querySelector(
      'section[aria-labelledby="creator-summary-heading"] > div.min-w-0',
    )
    return summary ? summary.getBoundingClientRect().height : -1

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

/** Parse a CSS hex colour into its red/green/blue channels. */
export function hexToRgb(hex: string): Rgb {
  const value = hex.replace('#', '')
  return [
    Number.parseInt(value.slice(0, 2), 16),
    Number.parseInt(value.slice(2, 4), 16),
    Number.parseInt(value.slice(4, 6), 16),
  ]
}
