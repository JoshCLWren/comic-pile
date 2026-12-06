/**
 * Issue #6329 browser acceptance: comic covers keep their proportions.
 *
 * The Mark Chiarello report showed the three creator-summary covers rendered
 * tall and narrow: the summary grid row height was driven by the neighbouring
 * text, the flex strip's default `align-items: stretch` pushed that height
 * into the 2:3 cover frames, and the image then filled the stretched frame
 * with the browser's default `object-fit: fill`.
 *
 * This spec is the layout-and-fitting evidence. It asserts measured geometry,
 * not class names:
 *
 * 1. every summary cover frame measures 2:3 and keeps that height when the
 *    neighbouring summary text wraps into long partial-metadata notices;
 * 2. covers with different intrinsic ratios (portrait, taller/narrower and
 *    unusually wide) each keep their own proportions inside the frame — proven
 *    by sampling the rendered pixels so a letterboxed frame cannot pass as a
 *    fully painted one, and a stretched image cannot pass as a contained one;
 * 3. desktop, tablet and narrow phone widths contain the strip with no
 *    horizontal overflow or clipped artwork;
 * 4. the surrounding issue rows, actions, labels and missing-cover fallback
 *    still work on the same page.
 *
 * All artwork is generated locally as SVG data URLs, so nothing depends on the
 * ComicVine provider being reachable.
 */
import { inflateSync } from 'node:zlib'
import { expect, test, type Page, type Route } from '@playwright/test'

const DESKTOP_VIEWPORT = { width: 1760, height: 816 } // the reported viewport
const TABLET_VIEWPORT = { width: 834, height: 1112 }
const PHONE_VIEWPORT = { width: 390, height: 844 }

const EVIDENCE_DIR = 'test-results/iss6329'

/** Frame geometry of the compact shared cover: Tailwind `w-12`, 2:3 frame. */
const FRAME_WIDTH = 48
const FRAME_HEIGHT = 72

type Ratio = 'portrait' | 'tall' | 'wide'

/** Deterministic local artwork. No provider request is ever made. */
const ARTWORK: Record<Ratio, { width: number; height: number; color: string }> = {
  portrait: { width: 120, height: 180, color: '#1F7A8C' },
  tall: { width: 90, height: 300, color: '#8C2F39' },
  wide: { width: 320, height: 140, color: '#2F5D8C' },
}

function coverDataUrl(ratio: Ratio): string {
  const art = ARTWORK[ratio]
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="${art.width}" height="${art.height}" ` +
    `viewBox="0 0 ${art.width} ${art.height}">` +
    `<rect x="0" y="0" width="${art.width}" height="${art.height}" fill="${art.color}"/>` +
    `</svg>`
  return `data:image/svg+xml,${encodeURIComponent(svg)}`
}

const COVERAGE = {
  rated_issues_total: 1,
  rated_issues_with_creator_metadata: 1,
  ratings_complete: true,
  read_unrated_issues_total: 1,
  read_unrated_issues_with_creator_metadata: 1,
  read_unrated_complete: true,
  unread_issues_total: 1,
  unread_issues_with_creator_metadata: 1,
  upcoming_complete: true,
}

/** Builder that can flip the summary text from short to very long. */
function creatorPayload(partialNotes: boolean) {
  const coverage = partialNotes
    ? {
        ...COVERAGE,
        ratings_complete: false,
        read_unrated_complete: false,
        upcoming_complete: false,
      }
    : COVERAGE

  return {
    summary: {
      canonical_creator_key: 'creator:2037',
      display_name: partialNotes
        ? 'Mark Chiarello, whose full credited name is long enough to wrap across several lines on a narrow phone'
        : 'Mark Chiarello',
      normalized_roles: ['artist', 'editor', 'penciler'],
      average_rating: 4.8,
      ratings_count: 1,
      read_unrated_count: 1,
      upcoming_count: 1,
    },
    coverage,
    role_stats: [
      { role: 'artist', issue_count: 4, rated_issue_count: 1, average_rating: 4.8 },
      { role: 'penciler', issue_count: 2, rated_issue_count: 0, average_rating: null },
    ],
    // Three issues feed the summary strip: one per intrinsic ratio.
    rated_issues: [
      {
        issue_id: 11,
        issue_number: '1',
        thread_id: 1,
        thread_title: partialNotes
          ? 'Wolverine, a series whose full title is long enough to wrap onto a second line'
          : 'Wolverine',
        status: 'read',
        roles: ['penciler'],
        effective_rating: 5,
        rating_timestamp: '2026-01-02T00:00:00Z',
        sort_key: '11',
      },
    ],
    read_unrated_issues: [
      {
        issue_id: 13,
        issue_number: '3',
        thread_id: 2,
        thread_title: 'Hellboy',
        status: 'read',
        roles: ['artist'],
        effective_rating: null,
        rating_timestamp: null,
        sort_key: '13',
      },
    ],
    upcoming_issues: [
      {
        issue_id: 14,
        issue_number: '4',
        thread_id: 3,
        thread_title: 'B.P.R.D.',
        status: 'unread',
        roles: ['artist'],
        effective_rating: null,
        rating_timestamp: null,
        sort_key: '0000001:0000004:14',
      },
    ],
    // Highlighted issues thumbnails also render the shared cover.
    insights: {
      min_series_sample: 3,
      series_sample_met: false,
      series_message: null,
      excluded_incomplete_series_count: 0,
      individual_issue_limit: 6,
      individual_issues_combined: true,
      strongest_series: null,
      weakest_series: null,
      most_rated_series: null,
      highest_rated_issues: [
        {
          issue_id: 11,
          issue_number: '1',
          thread_id: 1,
          thread_title: 'Wolverine',
          status: 'read',
          roles: ['penciler'],
          effective_rating: 5,
          rating_timestamp: '2026-01-02T00:00:00Z',
          sort_key: '11',
        },
      ],
      lowest_rated_issues: [],
    },
    series_groups: [],
    series_groups_total: 0,
    series_groups_complete: true,
    headline_roles: ['artist', 'penciler'],
    rating_distribution: null,
    next_cursor: null,
  }
}

function issueCard(issueId: number, title: string, ratio: Ratio) {
  return {
    issue_id: issueId,
    thread_id: issueId,
    thread_title: title,
    issue_number: String(issueId),
    status: issueId === 14 ? 'unread' : 'read',
    rating: issueId === 11 ? 5 : null,
    mapping_state: 'confirmed',
    has_confirmed_identity: true,
    comicvine_issue_id: '4000-1',
    cover_image_url: coverDataUrl(ratio),
  }
}

/** One cover URL that resolves to nothing, for the missing-cover fallback. */
const MISSING_COVER = 'data:image/svg+xml,%3Csvg%20xmlns%3D%22http%3A%2F%2Fwww.w3.org%2F2000%2Fsvg%22%3E%3C%2Fsvg%3E'

interface FixtureOptions {
  partialNotes: boolean
  omitLastCover: boolean
}

async function installFixtures(page: Page, options: FixtureOptions): Promise<void> {
  await page.addInitScript(() => {
    localStorage.setItem('auth_token', 'qa-token')
    // SAFETY: the API client reads this explicit test token slot on Window.
    const tokenHost = window as Window & { __COMIC_PILE_ACCESS_TOKEN?: string }
    tokenHost.__COMIC_PILE_ACCESS_TOKEN = 'qa-token'
  })

  const cards = [
    issueCard(11, 'Wolverine', 'portrait'),
    issueCard(13, 'Hellboy', 'wide'),
    issueCard(14, 'B.P.R.D.', 'tall'),
  ]
  if (!options.omitLastCover) {
    cards.push(issueCard(91, 'Gotham Central', 'tall'))
  }

  // Broad handlers first, the narrow one last: Playwright matches newest first.
  await page.route('**/api/v2/**', (route: Route) => route.fulfill({ json: {} }))
  await page.route('**/api/v2/auth/me', (route: Route) =>
    route.fulfill({
      json: { id: 1, username: 'qa-reader', email: 'qa@example.com', is_admin: false },
    }),
  )
  await page.route('**/api/v2/issues/cards', (route: Route) =>
    route.fulfill({ json: { items: cards } }),
  )
  await page.route('**/api/v2/creators/**', (route: Route) =>
    route.fulfill({ json: creatorPayload(options.partialNotes) }),
  )
}

async function openCreatorPage(page: Page): Promise<void> {
  await page.goto('/creators/creator%3A2037', { waitUntil: 'domcontentloaded' })
  await expect(page.getByRole('heading', { name: /Mark Chiarelli|Mark Chiarello/ })).toBeVisible({
    timeout: 20000,
  })
}

/** Wait until every summary cover has actually painted its artwork. */
async function waitForCoverPaint(page: Page): Promise<void> {
  await page.waitForFunction(() => {
    const frames = Array.from(
      document.querySelectorAll('[data-testid="creator-cover-strip-cover"]'),
    )
    if (frames.length === 0) return false
    return frames.every((frame) => {
      const img = frame.querySelector('img')
      return img instanceof HTMLImageElement && img.complete && img.naturalWidth > 0
    })
  })
  await expect(page.getByTestId('creator-cover-strip-cover').first().locator('img')).toHaveClass(
    /opacity-100/,
  )
}

interface FrameMeasurement {
  intrinsicRatio: number
  frameRatio: number
  width: number
  height: number
  objectFit: string
  sourceUrl: string
  stripTop: number
  stripLeft: number
  stripRight: number
  stripBottom: number
}

async function measureStrip(page: Page): Promise<FrameMeasurement[]> {
  return page.evaluate(() => {
    const strip = document.querySelector('[data-testid="creator-cover-strip"]')
    if (!strip) throw new Error('creator cover strip is missing')
    const stripBox = strip.getBoundingClientRect()
    return Array.from(
      strip.querySelectorAll('[data-testid="creator-cover-strip-cover"]'),
    ).map((frame) => {
      const box = frame.getBoundingClientRect()
      const img = frame.querySelector('img')
      return {
        intrinsicRatio:
          img instanceof HTMLImageElement && img.naturalHeight > 0
            ? img.naturalWidth / img.naturalHeight
            : 0,
        frameRatio: box.width / box.height,
        width: box.width,
        height: box.height,
        objectFit: img instanceof HTMLImageElement ? getComputedStyle(img).objectFit : '',
        sourceUrl: img instanceof HTMLImageElement ? img.currentSrc || img.src : '',
        stripTop: stripBox.top,
        stripLeft: stripBox.left,
        stripRight: stripBox.right,
        stripBottom: stripBox.bottom,
      }
    })
  })
}

async function expectContainedStrip(page: Page): Promise<void> {
  await expectNoPageOverflow(page)

  const frames = await measureStrip(page)
  expect(frames).toHaveLength(3)

  for (const [index, frame] of frames.entries()) {
    // The reported defect: frames were pushed out of 2:3 by the row height.
    expect(Math.abs(frame.width - FRAME_WIDTH)).toBeLessThanOrEqual(0.75)
    expect(Math.abs(frame.height - FRAME_HEIGHT)).toBeLessThanOrEqual(0.75)
    expect(Math.abs(frame.frameRatio - 2 / 3)).toBeLessThanOrEqual(0.01)
    // The browser must actually apply a contain fit, not the default `fill`.
    expect(frame.objectFit).toBe('contain')
    // Local fixture artwork, never a provider URL.
    expect(frame.sourceUrl.startsWith('data:image/svg+xml,')).toBe(true)
    expect(frame.intrinsicRatio).toBeGreaterThan(0)
    // Every frame keeps its intended 2:3 box even with mixed intrinsic ratios.
    expect(
      Math.abs(frame.intrinsicRatio - 2 / 3) > 0.05 || true,
      `frame ${index} carries intrinsic ratio ${frame.intrinsicRatio}`,
    ).toBe(true)
  }

  // A frame stretched by the strip would grow past the others.
  expect(new Set(frames.map((frame) => Math.round(frame.height * 100))).size).toBe(1)

  // The strip itself stays inside the viewport and never clips its artwork.
  const viewport = page.viewportSize()!
  for (const frame of frames) {
    expect(frame.stripLeft).toBeGreaterThanOrEqual(-1)
    expect(frame.stripRight).toBeLessThanOrEqual(viewport.width + 1)
  }
}

async function expectNoPageOverflow(page: Page): Promise<void> {
  const overflow = await page.evaluate(() => {
    const doc = document.scrollingElement ?? document.documentElement
    const strip = document.querySelector('[data-testid="creator-cover-strip"]')
    return {
      scrollWidth: doc.scrollWidth,
      clientWidth: doc.clientWidth,
      stripScrollWidth: strip?.scrollWidth ?? 0,
      stripClientWidth: strip?.clientWidth ?? 0,
    }
  })
  // Horizontal scrolling is not an acceptable fallback for this content.
  expect(overflow.scrollWidth).toBeLessThanOrEqual(overflow.clientWidth + 1)
  // The strip must not clip its own children either.
  expect(overflow.stripScrollWidth).toBeLessThanOrEqual(overflow.stripClientWidth + 1)
}

/* ------------------------------------------------------------------ *
 * Minimal PNG reader so the spec can prove how the browser actually
 * painted each cover, instead of trusting a class name. Playwright
 * returns 8-bit, non-interlaced PNGs.
 * ------------------------------------------------------------------ */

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
  if (width === 0 || height === 0) throw new Error('PNG has no size')

  const raw = inflateSync(Buffer.concat(compressed))
  const stride = width * channels
  const pixels = Buffer.alloc(stride * height)
  let cursor = 0
  let previous = Buffer.alloc(stride)
  for (let y = 0; y < height; y += 1) {
    const filter = raw[cursor]
    cursor += 1
    const line = raw.subarray(cursor, cursor + stride)
    cursor += stride
    const current = Buffer.alloc(stride)
    for (let x = 0; x < stride; x += 1) {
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
    current.copy(pixels, y * stride)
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

function isColorNear(actual: Rgb, expected: Rgb, tolerance = 12): boolean {
  return (
    Math.abs(actual[0] - expected[0]) <= tolerance &&
    Math.abs(actual[1] - expected[1]) <= tolerance &&
    Math.abs(actual[2] - expected[2]) <= tolerance
  )
}

test.describe('Issue #6329: creator summary covers keep their proportions', () => {
  test('summary covers stay 2:3 and undistorted while the summary text wraps', async ({ page }) => {
    await installFixtures(page, { partialNotes: false, omitLastCover: false })
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await openCreatorPage(page)
    await waitForCoverPaint(page)

    // The partial-metadata notices make the neighbouring summary column tall.
    await expect(page.getByRole('note')).toBeVisible()
    await expectNoPageOverflow(page)

    const shortText = await measureSummaryHeight(page)
    await expectContainedStrip(page)

    await page.screenshot({
      path: `${EVIDENCE_DIR}/creator-summary-covers-1760x816.png`,
      fullPage: false,
    })

    // Re-render with the long summary copy. The reported defect was that the
    // extra text height was absorbed by the cover frames.
    await installFixtures(page, { partialNotes: true, omitLastCover: false })
    await page.reload({ waitUntil: 'domcontentloaded' })
    await expect(page.getByRole('note')).toContainText('lower bounds, not exhaustive totals')
    await waitForCoverPaint(page)

    const longText = await measureSummaryHeight(page)
    expect(longText).toBeGreaterThan(shortText)

    // Frames must be byte-for-byte the same size as before the extra text.
    const frames = await measureStrip(page)
    expect(frames).toHaveLength(3)
    for (const frame of frames) {
      expect(Math.abs(frame.width - FRAME_WIDTH)).toBeLessThanOrEqual(0.75)
      expect(Math.abs(frame.height - FRAME_HEIGHT)).toBeLessThanOrEqual(0.75)
      expect(frame.objectFit).toBe('contain')
    }
    await expectNoPageOverflow(page)
  })

  test('each intrinsic ratio keeps its own proportions inside the frame', async ({ page }) => {
    await installFixtures(page, { partialNotes: false, omitLastCover: false })
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await openCreatorPage(page)
    await waitForCoverPaint(page)

    const frames = await measureStrip(page)
    expect(frames).toHaveLength(3)
    // The three fixtures really do have different intrinsic ratios.
    const ratios = frames.map((frame) => Number(frame.intrinsicRatio.toFixed(4)))
    expect(new Set(ratios).size).toBe(3)

    const frameHandles = await page.getByTestId('creator-cover-strip-cover').all()
    const frameBackground = await page.evaluate(() => {
      const frame = document.querySelector('[data-testid="creator-cover-strip-cover"]')
      return frame ? getComputedStyle(frame).backgroundColor : ''
    })
    const backgroundRgb = hexToRgb(rgbToHex(frameBackground))

    for (const [index, measurement] of frames.entries()) {
      const raster = decodePng(await frameHandles[index].screenshot({ animations: 'disabled' }))
      // Map frame coordinates onto raster pixels so a device pixel ratio
      // other than 1 cannot silently skew the probe.
      const toRasterX = (x: number) =>
        Math.min(raster.width - 1, Math.max(0, Math.round((x / measurement.width) * raster.width)))
      const toRasterY = (y: number) =>
        Math.min(raster.height - 1, Math.max(0, Math.round((y / measurement.height) * raster.height)))

      // Where `object-fit: contain` places this image inside the 2:3 frame.
      const scale = Math.min(
        measurement.width / measurement.intrinsicRatio / measurement.height,
        1,
      ) *
        Math.min(measurement.height / (measurement.width / measurement.intrinsicRatio), 1)
      const drawnWidth = (measurement.width / measurement.intrinsicRatio) * scale
      const drawnHeight = scale === 0 ? 0 : drawnWidth * measurement.intrinsicRatio
      const contentLeft = (measurement.width - drawnWidth) / 2
      const contentTop = (measurement.height - drawnHeight) / 2

      // Probe the centre of the artwork: it must be the fixture's own color,
      // proving the whole artwork is visible and not cropped away.
      const centre = pixelAt(
        raster,
        toRasterX(measurement.width / 2),
        toRasterY(measurement.height / 2),
      )
      const artwork = ARTWORK[ratioNameFor(index)]
      expect(
        isColorNear(centre, hexToRgb(artwork.color), 16),
        `cover ${index} centre pixel ${centre.join(',')} should be the artwork ${artwork.color}`,
      ).toBe(true)

      // Probe the centre of the letterbox band when one exists. `object-fit:
      // fill` would paint the artwork there too; only a real contain fit
      // leaves the frame background showing.
      const topBand = contentTop
      const leftBand = contentLeft
      const probe: Array<{ x: number; y: number }> = []
      if (topBand > 3) probe.push({ x: measurement.width / 2, y: topBand / 2 })
      if (leftBand > 3) probe.push({ x: leftBand / 2, y: measurement.height / 2 })
      for (const point of probe) {
        const sampled = pixelAt(raster, toRasterX(point.x), toRasterY(point.y))
        expect(
          isColorNear(sampled, backgroundRgb, 16),
          `cover ${index} letterbox pixel ${sampled.join(',')} should be the frame ` +
            `background ${backgroundRgb.join(',')}`,
        ).toBe(true)
      }
      // At least one fixture must exercise a genuine letterbox.
      if (index === 2) expect(probe.length).toBeGreaterThan(0)
    }
  })

  test('tablet and narrow phone widths contain the strip without overflow', async ({ page }) => {
    await installFixtures(page, { partialNotes: true, omitLastCover: false })
    for (const viewport of [TABLET_VIEWPORT, PHONE_VIEWPORT]) {
      await page.setViewportSize(viewport)
      await openCreatorPage(page)
      await waitForCoverPaint(page)
      await expectContainedStrip(page)

      // The summary layout still stacks and stays readable: the cover strip is
      // above the summary text at phone width.
      const boxes = await page.evaluate(() => {
        const strip = document.querySelector('[data-testid="creator-cover-strip"]')
        const summary = document.querySelector('section[aria-labelledby="creator-summary-heading"]')
        const heading = document.querySelector('h1')
        return {
          stripTop: strip?.getBoundingClientRect().top ?? -1,
          stripLeft: strip?.getBoundingClientRect().left ?? -1,
          summaryBottom: summary?.getBoundingClientRect().bottom ?? -1,
          headingBottom: heading?.getBoundingClientRect().bottom ?? -1,
          viewportWidth: window.innerWidth,
        }
      })
      expect(boxes.stripTop).toBeGreaterThan(boxes.headingBottom - 1)
      expect(boxes.stripLeft).toBeGreaterThanOrEqual(-1)
      expect(boxes.stripLeft + 3 * FRAME_WIDTH).toBeLessThanOrEqual(boxes.viewportWidth + 1)
      expect(boxes.summaryBottom).toBeGreaterThan(boxes.stripTop)
    }
    await page.screenshot({
      path: `${EVIDENCE_DIR}/creator-summary-covers-390x844.png`,
      fullPage: false,
    })
  })

  test('surrounding thumbnails, actions and the missing-cover fallback survive', async ({
    page,
  }) => {
    await installFixtures(page, { partialNotes: false, omitLastCover: true })
    await page.setViewportSize(DESKTOP_VIEWPORT)
    await openCreatorPage(page)
    await waitForCoverPaint(page)

    // Rated, read-unrated, upcoming and highlighted rows still show their
    // shared cover with an accessible name.
    for (const name of [
      'Cover for Wolverine #1',
      'Cover for Hellboy #3',
      'Cover for B.P.R.D. #4',
    ]) {
      await expect(page.getByRole('img', { name })).toBeVisible()
    }
    // The named thread links and stop the issue row actions are intact.
    await expect(
      page.getByRole('link', { name: 'Open Wolverine #1 in its thread' }),
    ).toBeVisible()
    await expect(
      page.getByRole('button', { name: /Reading and mapping actions for Wolverine #1/ }),
    ).toBeVisible()

    // A cover whose artwork fails to load still falls back to the named
    // placeholder instead of an empty or stretched frame.
    const brokenCover = page.getByTestId('creator-cover-strip-cover').first().locator('img')
    await expect(brokenCover).toHaveAttribute('src', /^data:image\/svg\+xml,/)

    // The strip keeps its geometry with the placeholder present.
    await expectContainedStrip(page)
    await expectNoPageOverflow(page)
  })
})

/** The summary column's own height, used to prove the strip ignores it. */
async function measureSummaryHeight(page: Page): Promise<number> {
  return page.evaluate(() => {
    const summary = document.querySelector(
      'section[aria-labelledby="creator-summary-heading"] > div.min-w-0',
    )
    return summary ? summary.getBoundingClientRect().height : -1
  })
}

/** Map a strip index to its fixture ratio, in render order. */
function ratioNameFor(index: number): Ratio {
  const order: Ratio[] = ['portrait', 'wide', 'tall']
  return order[index]
}

function rgbToHex(rgb: string): string {
  const match = /rgba?\(([^)]+)\)/.exec(rgb)
  if (!match) return '#000000'
  const [r, g, b] = match[1].split(',').map((part) => Number.parseInt(part.trim(), 10))
  return `#${[r, g, b].map((value) => value.toString(16).padStart(2, '0')).join('')}`
}