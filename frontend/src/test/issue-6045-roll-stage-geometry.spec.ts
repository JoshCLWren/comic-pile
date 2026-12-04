/**
 * Issue #6045 — rendered geometry for the single Roll hero die.
 *
 * Uses deterministic API fixtures (no production data, no writes) so the same
 * measurement can run in CI. The assertions target measured rectangles: the
 * projected 3D object's camera frame is checked through the die button stage,
 * and the page must not scroll or hide controls at normal populated sizes.
 */
import { expect, type Locator, type Page } from '@playwright/test'
import { test } from './fixtures'

const DICE = [2, 4, 6, 8, 10, 12, 20] as const

interface Geometry {
  stage: { width: number; height: number }
  die: { width: number; height: number; top: number; bottom: number }
  canvas: { width: number; height: number }
  detail: {
    stageClientHeight: number
    stageVar: string
    hero: { width: number; height: number; top: number; bottom: number }
    meta: { width: number; height: number; top: number; bottom: number }
    zone: { width: number; height: number; top: number; bottom: number }
    rollRoot: { width: number; height: number; top: number; bottom: number }
    rollRootHeight: string
    rollRootClass: string
    mainPadding: string
    mainPaddingBottom: number
    rollRootBottom: number
  }
  viewport: { width: number; height: number; scrollHeight: number; scrollWidth: number }
  nav: { top: number; height: number; visible: boolean }
}

const thread = (id: number) => ({
  id,
  title: `Stage Comic ${id}`,
  issues_remaining: 2,
  queue_position: id,
  issue_id: id * 10,
  issue_number: '1',
  next_issue_id: id * 10,
  next_issue_number: '1',
  total_issues: 2,
  reading_progress: null,
  tags: [],
  route_labels: [],
  overflow_routes_count: 0,
})

async function installFixtures(page: Page, selectedDie: { value: number }) {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
  await page.context().route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const path = url.pathname
    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: {} } })
    }
    if (path.endsWith('/v2/auth/refresh')) return route.fulfill({ json: { access_token: 'test-access-token' } })
    if (path.endsWith('/v2/auth/csrf')) return route.fulfill({ json: { csrf_token: 'test-csrf' } })
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({ json: {
        die: selectedDie.value,
        default_die: 6,
        ladder: [...DICE],
        last_roll: null,
      } })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      return route.fulfill({ json: {
        die: selectedDie.value,
        thread_ids: Array.from({ length: selectedDie.value }, (_, index) => index + 1),
        issue_ids: Array.from({ length: selectedDie.value }, (_, index) => (index + 1) * 10),
        pool_reason: 'ready',
      } })
    }
    if (path.endsWith('/issues/cards')) {
      // SAFETY: this fixture route only receives the Roll card batch body,
      // which is a plain object with an `issue_ids` array by contract.
      const body = route.request().postDataJSON() as { issue_ids: number[] }
      return route.fulfill({ json: { items: (body.issue_ids ?? []).map((issueId) => ({
        issue_id: issueId,
        thread_id: issueId / 10,
        thread_title: `Stage Comic ${issueId / 10}`,
        issue_number: '1',
        status: 'unread',
        mapping_state: 'unmapped',
        has_confirmed_identity: false,
        cover_image_url: null,
      })) } })
    }
    if (path.endsWith('/roll/bootstrap')) {
      return route.fulfill({ json: {
        session_id: 1,
        user_id: 1,
        current_die: selectedDie.value,
        manual_die: null,
        pending_thread_id: null,
        last_rolled_result: null,
        session_mode: {
          active_bandwidth: 'balanced',
          predicted_bandwidth: 'balanced',
          bandwidth_confidence: 0.6,
          bandwidth_source: 'default',
          bandwidth_version: null,
          active_intent: 'momentum',
          predicted_intent: 'momentum',
          intent_confidence: 0.6,
          intent_source: 'default',
          intent_version: null,
          session_mode_correction_guidance: null,
        },
        active_thread: null,
        bandwidth: null,
        pool_reason: 'ready',
        last_read: null,
        snoozed_threads: [],
        snoozed_count: 0,
        rollable: Array.from({ length: 20 }, (_, index) => ({
          thread: thread(index + 1),
          issue: { id: (index + 1) * 10, number: '1' },
          routes: [],
          overflow_routes_count: 0,
        })),
      } })
    }
    if (path.endsWith('/reading-graph')) {
      return route.fulfill({ json: {
        status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [],
        affected_lists: [], affected_threads: [], unresolved_reference_count: 0,
      } })
    }
    if (path.includes('/tags')) return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
    if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
    if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
    if (path.includes('/connected')) return route.fulfill({ json: { connected_threads: [] } })
    return route.fulfill({ json: [] })
  })
}

async function selectDie(page: Page, die: number, selectedDie: { value: number }) {
  if ((await page.viewportSize()?.width ?? 0) >= 768) {
    await page.locator('#die-selector').getByRole('button', { name: `d${die}`, exact: true }).click()
  } else {
    await page.getByRole('button', { name: /^current die d\d+$/i }).click()
    await page.getByRole('dialog', { name: 'Select Die' }).getByRole('button', { name: `d${die}`, exact: true }).click()
  }
  selectedDie.value = die
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText(`Candidates (${die})`)
}

async function measure(page: Page): Promise<Geometry> {
  return page.evaluate(() => {
    const box = (element: Element | null) => {
      if (!element) return { width: 0, height: 0, top: 0, bottom: 0 }
      const rect = element.getBoundingClientRect()
      return { width: rect.width, height: rect.height, top: rect.top, bottom: rect.bottom }
    }
    const stage = document.querySelector('[data-testid="roll-stage"]')
    const die = document.querySelector('[data-testid="main-die-3d"]')
    const canvas = document.querySelector('[data-testid="main-die-3d"] canvas')
    const hero = document.querySelector('.roll-die-hero')
    const meta = document.querySelector('.roll-stage-meta')
    const zone = document.querySelector('.roll-dice-zone')
    const root = document.getElementById('root')
    const rollRoot = document.querySelector('[data-testid="roll-workspace"]')?.parentElement
    return {
      stage: box(stage),
      die: box(die),
      canvas: box(canvas),
      detail: {
        stageClientHeight: stage?.clientHeight ?? 0,
        stageVar: stage instanceof HTMLElement ? stage.style.getPropertyValue('--roll-hero-size') : '',
        hero: box(hero),
        meta: box(meta),
        zone: box(zone),
        rollRoot: box(rollRoot ?? null),
        rollRootHeight: rollRoot instanceof HTMLElement ? getComputedStyle(rollRoot).height : '',
        rollRootClass: rollRoot?.className ?? '',
        mainPadding: getComputedStyle(document.querySelector('main')!).padding,
        mainPaddingBottom: Number.parseFloat(
          getComputedStyle(document.querySelector('main')!).paddingBottom,
        ),
        rollRootBottom: box(rollRoot ?? null).bottom,
      },
      // The fixed mobile nav is the real bottom edge of the usable viewport; the
      // shell's clearance has to land the cockpit above it (#6027).
      nav: (() => {
        const nav = document.querySelector('nav[aria-label="Mobile navigation"]')
        if (!nav) return { top: 0, height: 0, visible: false }
        const rect = nav.getBoundingClientRect()
        return {
          top: rect.top,
          height: rect.height,
          visible: getComputedStyle(nav).display !== 'none',
        }
      })(),
      viewport: {
        width: window.innerWidth,
        height: window.innerHeight,
        scrollHeight: root?.scrollHeight ?? 0,
        scrollWidth: root?.scrollWidth ?? 0,
      },
    }
  })
}

type Rgb = [number, number, number]

interface CanvasSamples {
  background: Rgb
  corners: Rgb[]
  paintedRatio: number
}

/**
 * Sample the composited die canvas. The page background is opaque, so a
 * rectangular halo shows up as four corner pixels darker than the page; a
 * transparent stage keeps every corner at the page background while the centre
 * still paints the projected solid.
 */
async function readCanvasSamples(page: Page, canvas: Locator): Promise<CanvasSamples> {
  const pngBase64 = (await canvas.screenshot()).toString('base64')
  return page.evaluate(async (base64): Promise<CanvasSamples> => {
    const image = new Image()
    image.src = `data:image/png;base64,${base64}`
    await image.decode()
    const surface = document.createElement('canvas')
    surface.width = image.naturalWidth
    surface.height = image.naturalHeight
    const context = surface.getContext('2d')
    if (!context) throw new Error('Unable to decode the die canvas pixels')
    context.drawImage(image, 0, 0)
    const data = context.getImageData(0, 0, surface.width, surface.height).data
    const backgroundMatch = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(
      getComputedStyle(document.body).backgroundColor,
    )
    const background: Rgb = backgroundMatch
      ? [Number(backgroundMatch[1]), Number(backgroundMatch[2]), Number(backgroundMatch[3])]
      : [20, 23, 29]
    const pixel = (x: number, y: number): Rgb => {
      const index = (y * surface.width + x) * 4
      return [data[index], data[index + 1], data[index + 2]]
    }
    const corners: Rgb[] = [
      pixel(0, 0),
      pixel(surface.width - 1, 0),
      pixel(0, surface.height - 1),
      pixel(surface.width - 1, surface.height - 1),
    ]
    let sampled = 0
    let painted = 0
    for (let y = 0; y < surface.height; y += 4) {
      for (let x = 0; x < surface.width; x += 4) {
        sampled += 1
        const color = pixel(x, y)
        if (color.some((value, channel) => Math.abs(value - background[channel]) > 14)) {
          painted += 1
        }
      }
    }
    return { background, corners, paintedRatio: painted / sampled }
  }, pngBase64)
}

/** Sample five real animation frames, including the idle rotation. */
async function silhouetteSamples(page: Page): Promise<CanvasSamples[]> {
  const canvas = page.locator('#main-die-3d canvas')
  await expect(canvas).toBeVisible()
  const samples: CanvasSamples[] = []
  for (let frame = 0; frame < 5; frame += 1) {
    await page.evaluate(
      () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())),
    )
    samples.push(await readCanvasSamples(page, canvas))
  }
  return samples
}

function expectSilhouetteOnly(samples: CanvasSamples[]): void {
  for (const sample of samples) {
    for (const corner of sample.corners) {
      for (let channel = 0; channel < 3; channel += 1) {
        expect(Math.abs(corner[channel] - sample.background[channel])).toBeLessThanOrEqual(24)
      }
    }
    expect(sample.paintedRatio).toBeGreaterThan(0.08)
  }
}

// Representative CSS viewports from #6027, plus the tablet and desktop states
// that must keep their existing layout.
const viewports = [
  { name: 'desktop-1440x900', width: 1440, height: 900 },
  { name: 'desktop-1024x768', width: 1024, height: 768 },
  { name: 'tablet-768x1024', width: 768, height: 1024 },
  { name: 'iphone-430x932', width: 430, height: 932 },
  { name: 'pixel-393x852', width: 393, height: 852 },
  { name: 'mobile-390x844', width: 390, height: 844 },
  { name: 'iphone-se-375x667', width: 375, height: 667 },
  { name: 'narrow-320x568', width: 320, height: 568 },
]

for (const viewport of viewports) {
  for (const die of DICE) {
    test(`stage geometry d${die} at ${viewport.name}`, async ({ page }) => {
      const selectedDie = { value: 6 }
      await installFixtures(page, selectedDie)
      await page.setViewportSize({ width: viewport.width, height: viewport.height })
      await page.goto('/', { waitUntil: 'domcontentloaded' })
      await expect(page.getByTestId('roll-stage')).toBeVisible()
      await selectDie(page, die, selectedDie)

      await expect(
        page.locator('[data-testid="main-die-3d"] canvas, [data-testid="dice-3d-fallback"]').first(),
      ).toBeVisible()

      const geometry = await measure(page)
      expect(geometry.die.width).toBeGreaterThan(0)
      // One hero button only: no board, gallery, miniature die or second roll.
      await expect(page.locator('#main-die-3d')).toHaveCount(1)
      await expect(page.getByTestId('roll-cover-board')).toHaveCount(0)
      await expect(page.getByTestId('roll-mobile-gallery')).toHaveCount(0)

      // The stage's limiting dimension is used by the die with only the
      // 12px rotation/focus inset on each side (±1px rounding).
      const stageFit = Math.max(
        160, // usable minimum for exceptionally short/zoomed viewports
        Math.min(geometry.stage.width - 24, geometry.stage.height - 24 - 48),
      )
      expect(Math.abs(geometry.die.width - stageFit)).toBeLessThanOrEqual(4)
      expect(geometry.die.width).toBeLessThanOrEqual(geometry.stage.width + 1)
      expect(geometry.die.height).toBeLessThanOrEqual(geometry.stage.height + 1)

      // Normal populated states do not scroll; short/zoomed exceptions may.
      if (viewport.height >= 568 && viewport.width >= 320) {
        expect(geometry.viewport.scrollHeight).toBeLessThanOrEqual(geometry.viewport.height + 1)
        expect(geometry.viewport.scrollWidth).toBeLessThanOrEqual(geometry.viewport.width + 1)
      }
      await expect(page.getByTestId('roll-candidates-trigger')).toBeVisible()
      await expect(page.getByRole('button', { name: /shuffle queue/i })).toBeVisible()
      await expect(page.getByRole('button', { name: /pick manually/i })).toBeVisible()

      // 44px minimum targets for the primary actions on every viewport (#6027).
      for (const name of [/shuffle queue/i, /pick manually/i]) {
        const target = await page.getByRole('button', { name }).boundingBox()
        expect(target?.height ?? 0).toBeGreaterThanOrEqual(44)
      }
      const candidatesTarget = await page.getByTestId('roll-candidates-trigger').boundingBox()
      expect(candidatesTarget?.height ?? 0).toBeGreaterThanOrEqual(44)

      if (viewport.width < 768) {
        // The fixed bottom nav is visible, and the shell (not the page) owns the
        // clearance: the cockpit ends above the nav and still fills the content
        // box instead of collapsing to a guessed remainder.
        expect(geometry.nav.visible).toBe(true)
        expect(geometry.nav.height).toBeGreaterThan(0)
        expect(geometry.detail.rollRootBottom).toBeLessThanOrEqual(geometry.nav.top + 1)
        expect(geometry.nav.top - geometry.detail.rollRootBottom).toBeLessThanOrEqual(24)
        expect(geometry.detail.mainPaddingBottom).toBeGreaterThanOrEqual(geometry.nav.height)
      }
    })
  }
}

test('hero stage keeps only a silhouette shadow on a transparent surround', async ({ page }) => {
  const selectedDie = { value: 6 }
  await installFixtures(page, selectedDie)
  await page.setViewportSize({ width: 1440, height: 900 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()
  await selectDie(page, 6, selectedDie)

  const styles = await page.evaluate(() => {
    const surface = (selector: string) => {
      const element = document.querySelector(selector)
      if (!element) return null
      const computed = getComputedStyle(element)
      return {
        background: computed.backgroundColor,
        boxShadow: computed.boxShadow,
        filter: computed.filter,
        opacity: computed.opacity,
        borderRadius: computed.borderRadius,
      }
    }
    return {
      stage: surface('[data-testid="roll-stage"]'),
      hero: surface('.roll-die-hero'),
      button: surface('#main-die-3d'),
      canvas: surface('.roll-dice-canvas'),
    }
  })

  // The retired shared `dice-state-*` treatment painted an opaque rectangular
  // halo and dimmed the hero at rest. Only the canvas may carry a shadow, and
  // it must be a silhouette-following drop shadow.
  for (const layer of [styles.stage, styles.hero, styles.button]) {
    expect(layer?.background).toMatch(/rgba\(0, 0, 0, 0\)|transparent/)
  }
  expect(styles.button?.boxShadow).toBe('none')
  expect(styles.button?.filter).toBe('none')
  expect(styles.button?.opacity).toBe('1')
  expect(styles.button?.borderRadius).toBe('50%')
  expect(styles.canvas?.filter).toContain('drop-shadow')

  expectSilhouetteOnly(await silhouetteSamples(page))

  // Warm denomination switch: the replacement solid keeps the transparent
  // surround instead of inheriting a rectangular layer.
  await selectDie(page, 20, selectedDie)
  expectSilhouetteOnly(await silhouetteSamples(page))
})

test('in-place dynamic viewport resize keeps the cockpit inside the shell', async ({ page }) => {
  const selectedDie = { value: 6 }
  await installFixtures(page, selectedDie)
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()

  // Browser chrome/orientation changes resize the dynamic viewport without a
  // remount; the shell and the measured die stage must both settle (#6027).
  const resizes = [
    { width: 390, height: 844 },
    { width: 320, height: 568 },
    { width: 430, height: 932 },
    { width: 393, height: 852 },
    { width: 375, height: 667 },
    { width: 844, height: 390 },
  ]
  for (const size of resizes) {
    await page.setViewportSize({ width: size.width, height: size.height })
    // Wait for the ResizeObserver-driven stage measurement, not a fixed delay.
    await page.evaluate(
      () => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))),
    )
    const geometry = await measure(page)
    const snapshot = () => page.evaluate(() => {
      const root = document.getElementById('root')
      const overflowing = Array.from(document.querySelectorAll('*'))
        .map((element) => {
          const rect = element.getBoundingClientRect()
          return {
            tag: element.tagName,
            cls: typeof (element as HTMLElement).className === 'string' ? (element as HTMLElement).className.slice(0, 100) : '',
            top: Math.round(rect.top),
            bottom: Math.round(rect.bottom),
            height: Math.round(rect.height),
          }
        })
        .filter((entry) => entry.bottom > window.innerHeight + 1)
        .slice(0, 25)
      return { innerHeight: window.innerHeight, scrollHeight: root?.scrollHeight ?? 0, overflowing }
    })
    // eslint-disable-next-line no-console
    console.log('RESIZE NOW', JSON.stringify(await snapshot()))
    await page.evaluate(() => new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))))
    // eslint-disable-next-line no-console
    console.log('RESIZE NEXT', JSON.stringify(await snapshot()))
    expect(geometry.viewport.scrollWidth).toBeLessThanOrEqual(size.width + 1)
    if (size.height >= 568) {
      expect(geometry.viewport.scrollHeight).toBeLessThanOrEqual(size.height + 1)
    }
    if (size.width < 768) {
      expect(geometry.detail.rollRootBottom).toBeLessThanOrEqual(geometry.nav.top + 1)
    }
  }
})

test('phone header keeps one control row with Reset Dice in the overflow menu', async ({ page }) => {
  const selectedDie = { value: 6 }
  await installFixtures(page, selectedDie)

  await page.setViewportSize({ width: 320, height: 568 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('roll-stage')).toBeVisible()

  // Phones keep one row: the tertiary die reset collapses into the shared
  // accessible overflow menu (#6027) instead of wrapping onto its own line.
  await expect(page.getByTestId('roll-header-overflow')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Reset Dice', exact: true })).toBeHidden()
  // The manual pick action stays visible, never menu-only.
  await expect(page.getByRole('button', { name: /pick manually/i })).toBeVisible()
  // The semantic page heading survives even though its label is visually quiet.
  await expect(page.getByRole('heading', { name: 'Roll', level: 1 })).toHaveCount(1)

  await page.getByTestId('roll-header-overflow').click()
  const resetItem = page.getByRole('menuitem', { name: 'Reset Dice' })
  await expect(resetItem).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(resetItem).toBeHidden()
  await expect(page.getByTestId('roll-header-overflow')).toBeFocused()

  // Pointer/desktop layouts keep the direct button and hide the menu trigger.
  await page.setViewportSize({ width: 1440, height: 900 })
  await expect(page.getByRole('button', { name: 'Reset Dice', exact: true })).toBeVisible()
  await expect(page.getByTestId('roll-header-overflow')).toBeHidden()
})

test('before/after evidence: hero die and compact controls at desktop and mobile', async ({ page }, testInfo) => {
  const selectedDie = { value: 6 }
  await installFixtures(page, selectedDie)
  for (const viewport of viewports.filter((entry) => ['desktop-1440x900', 'mobile-390x844'].includes(entry.name))) {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    await expect(
      page.locator('[data-testid="main-die-3d"] canvas, [data-testid="dice-3d-fallback"]').first(),
    ).toBeVisible()
    await page.screenshot({ path: testInfo.outputPath(`iss6045-after-${viewport.name}.png`) })
  }
})
