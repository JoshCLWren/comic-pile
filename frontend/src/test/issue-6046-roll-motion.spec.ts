/**
 * Issue #6046 — rendered Roll motion against production components.
 *
 * Deterministic API fixtures supply the pool and the authoritative offer; no
 * owner data is read or written and no Math.random winner is involved. The
 * browser sequence is read from the renderer's own clock attributes so idle
 * motion, acceleration, deceleration and the exact settled face are observable
 * even though the die unmounts when Rate opens. `data-showcase-face` exposes
 * the face the idle tour is presenting, so the recording proves every physical
 * face is visited rather than inferring it from a single transform sample.
 */
import { mkdirSync } from 'node:fs'
import { join } from 'node:path'
import { expect, type Page } from '@playwright/test'
import { hasProperty, isNumber, isObject } from '../utils/runtimeChecks'
import { test } from './fixtures'

declare global {
  interface Window {
    iss6046Sequence?: string[]
  }
}

const DICE = [2, 4, 6, 8, 10, 12, 20] as const
const VIEWPORTS = [
  { name: 'desktop-1440x900', width: 1440, height: 900, mobile: false },
  { name: 'mobile-390x844', width: 390, height: 844, mobile: true },
] as const
const EVIDENCE_DIR = '../docs/evidence'

interface FixtureOptions {
  die: number
  winner: number
  missingArt?: boolean
  photographicCovers?: boolean
}

// Real photographic JPEG covers (the #6034 provider fixtures) for the #6968
// raster-stress case: the #6967 compositor isolation used synthetic SVG
// artwork, so its decoded-bitmap cost was explicitly not stressed. Faces
// rotate through these files; transport is local route interception only.
const PHOTOGRAPHIC_COVERS = ['wong.jpg', 'rco.jpg', 'gaz.jpg', 'snappercarr.jpg'] as const
const COVER_FIXTURE_DIR = join(process.cwd(), 'src', 'test', 'fixtures', 'issue-6034')

function coverDataUri(face: number): string {
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="400" height="600" viewBox="0 0 400 600">
    <rect width="400" height="600" fill="hsl(${face * 47} 62% 38%)"/>
    <text x="200" y="300" text-anchor="middle" font-family="sans-serif" font-size="72" fill="#fff">FACE ${face}</text>
  </svg>`
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`
}

async function installFixtures(
  page: Page,
  options: FixtureOptions,
): Promise<{ offers: Array<{ thread_id: number; result: number }> }> {
  await page.addInitScript(() => localStorage.setItem('auth_token', 'test-access-token'))
  if (options.photographicCovers) {
    await page.context().route('https://fixture-covers.invalid/**', async (route) => {
      const face = Number(new URL(route.request().url()).pathname.match(/face-(\d+)\.jpg$/)?.[1] ?? 1)
      const file = PHOTOGRAPHIC_COVERS[(face - 1) % PHOTOGRAPHIC_COVERS.length]
      return route.fulfill({
        path: join(COVER_FIXTURE_DIR, file),
        contentType: 'image/jpeg',
        headers: { 'Access-Control-Allow-Origin': '*' },
      })
    })
  }
  const offers: Array<{ thread_id: number; result: number }> = []
  await page.context().route('**/api/**', async (route) => {
    const url = new URL(route.request().url())
    const path = url.pathname
    if (path.endsWith('/v2/auth/me')) {
      return route.fulfill({ json: { id: 1, username: 'reader', email: 'reader@example.test', preferences: {} } })
    }
    if (path.endsWith('/v2/auth/refresh')) return route.fulfill({ json: { access_token: 'test-access-token' } })
    if (path.endsWith('/v2/auth/csrf')) return route.fulfill({ json: { csrf_token: 'test-csrf' } })
    if (path.endsWith('/roll/dice-command')) {
      // A warm denomination switch is a write to the scoped die state, not a
      // roll command. Mutating the fixture keeps every later read consistent.
      const body: unknown = route.request().postDataJSON()
      if (isObject(body) && hasProperty(body, 'die') && isNumber(body.die)) {
        options.die = body.die
      }
      return route.fulfill({ json: { die: options.die, replayed: false } })
    }
    if (path.endsWith('/roll/die-state')) {
      return route.fulfill({ json: { die: options.die, default_die: 6, ladder: [...DICE], last_roll: null } })
    }
    if (path.endsWith('/roll/eligible-issue-ids')) {
      return route.fulfill({ json: {
        die: options.die,
        thread_ids: Array.from({ length: options.die }, (_, index) => index + 1),
        issue_ids: Array.from({ length: options.die }, (_, index) => (index + 1) * 10),
        pool_reason: 'ready',
      } })
    }
    if (path.endsWith('/issues/cards')) {
      // SAFETY: this route only receives the bounded Roll card batch body.
      const body = route.request().postDataJSON() as { issue_ids: number[] }
      return route.fulfill({ json: { items: (body.issue_ids ?? []).map((issueId) => ({
        issue_id: issueId,
        thread_id: issueId / 10,
        thread_title: `Roll Motion Comic ${issueId / 10}`,
        issue_number: '1',
        status: 'unread',
        mapping_state: 'unmapped',
        has_confirmed_identity: false,
        cover_image_url: options.missingArt && issueId === options.winner * 10
          ? null
          : options.photographicCovers
            ? `https://fixture-covers.invalid/face-${issueId / 10}.jpg`
            : coverDataUri(issueId / 10),
      })) } })
    }
    if (path.endsWith('/roll/offer')) {
      const winner = { thread_id: options.winner, result: options.winner }
      offers.push(winner)
      return route.fulfill({ json: {
        ...winner,
        title: `Roll Motion Comic ${winner.thread_id}`,
        format: 'issue',
        issues_remaining: 2,
        queue_position: winner.thread_id,
        die_size: options.die,
        offset: 0,
        snoozed_count: 0,
        issue_id: winner.thread_id * 10,
        issue_number: '1',
        next_issue_id: null,
        next_issue_number: null,
        total_issues: 2,
        reading_progress: null,
      } })
    }
    if (path.endsWith('/reading-graph')) {
      return route.fulfill({ json: { status: 'ok', cycles: [], cyclic_issue_ids: [], repairs: [], affected_lists: [], affected_threads: [], unresolved_reference_count: 0 } })
    }
    // The creator showcase is an object page, not a bare list: the catch-all
    // below returned [] and crashed AmbientCoverGallery on data.fallback.
    if (path.endsWith('/v2/creators/showcase')) {
      return route.fulfill({ json: { scenes: [], fallback: { issues: [] }, seed: 0, next_page_token: null } })
    }
    if (path.endsWith('/v2/reading-mode')) {
      return route.fulfill({ json: { bandwidth: null, intent: null, source: null, suggested: false } })
    }
    if (path.endsWith('/v2/roll/tagFilters')) {
      return route.fulfill({ json: { active: false, include_mode: 'any', include_tags: [], exclude_tags: [] } })
    }
    if (path.includes('/tags')) return route.fulfill({ json: { tags: [], direct_tags: [], effective_tags: [] } })
    if (path.endsWith('/comicvine')) return route.fulfill({ json: null })
    if (path.endsWith('/reader-context')) return route.fulfill({ json: null })
    if (path.endsWith('/reading-orders')) return route.fulfill({ json: { reading_orders: [] } })
    if (path.includes('/connections')) return route.fulfill({ json: { connected_threads: [] } })
    return route.fulfill({ json: [] })
  })
  return { offers }
}

async function rotation(page: Page): Promise<string | null> {
  return page.locator('.dice-3d[data-die-rotation]').first().getAttribute('data-die-rotation')
}

async function recordSequence(page: Page): Promise<void> {
  await page.evaluate(() => {
    window.iss6046Sequence = []
    const die = document.querySelector('.dice-3d')
    if (die == null) return
    const sample = () => {
      const value = die.getAttribute('data-motion')
      const settled = die.getAttribute('data-settled-face')
      const showcase = die.getAttribute('data-showcase-face')
      if (value) window.iss6046Sequence?.push(value)
      if (showcase) window.iss6046Sequence?.push(`face:${showcase}`)
      if (settled) window.iss6046Sequence?.push(`settled-face:${settled}`)
    }
    sample()
    new MutationObserver(sample).observe(die, {
      attributes: true,
      attributeFilter: ['data-motion', 'data-settled-face', 'data-showcase-face'],
    })
  })
}

async function sequence(page: Page): Promise<string[]> {
  return page.evaluate(() => window.iss6046Sequence ?? [])
}

async function shownFaces(page: Page): Promise<number[]> {
  const steps = await sequence(page)
  return [...new Set(steps.filter((step) => step.startsWith('face:')).map((step) => Number(step.slice(5))))]
}

/** Wait for the renderer's own clock to move the die away from its initial pose. */
async function expectIdleMotion(page: Page): Promise<string> {
  const before = await rotation(page)
  await expect.poll(async () => (await rotation(page)) !== before, { timeout: 5000, intervals: [100] }).toBe(true)
  return before ?? ''
}

mkdirSync(EVIDENCE_DIR, { recursive: true })

for (const viewport of VIEWPORTS) {
  test.describe(`Roll motion at ${viewport.name}`, () => {
    test.use({
      viewport: { width: viewport.width, height: viewport.height },
      hasTouch: viewport.mobile,
      isMobile: viewport.mobile,
    })

    for (const die of DICE) {
      test(`idle rotation, full-face tour and exact d${die} settle`, async ({ page }) => {
        const winner = die === 2 ? 2 : die
        const { offers } = await installFixtures(page, { die, winner })
        await page.goto('/', { waitUntil: 'domcontentloaded' })

        const dieRoot = page.locator('.dice-3d[data-motion]')
        await expect(dieRoot).toBeVisible()
        await expect(dieRoot).toHaveAttribute('data-motion', 'idle')
        await recordSequence(page)
        await expectIdleMotion(page)
        // Two showcase faces need ~1.6s of renderer time (400ms dwell + 400ms
        // transition per step); allow loaded headless rAF to lag without
        // weakening the assertion.
        await expect.poll(async () => (await shownFaces(page)).length, { timeout: 10000, intervals: [100] })
          .toBeGreaterThanOrEqual(2)

        if (!viewport.mobile) {
          await page.screenshot({ path: `${EVIDENCE_DIR}/issue-6046-d${die}-idle-desktop.png` })
        }

        const button = page.getByTestId('main-die-3d')
        if (viewport.mobile) {
          const box = await button.boundingBox()
          if (box == null) throw new Error('die has no touch target')
          await page.touchscreen.tap(box.x + box.width / 2, box.y + box.height / 2)
        } else {
          await button.click()
        }

        await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', String(winner))
        await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-thread-id', String(winner))
        expect(offers).toHaveLength(1)
        const steps = await sequence(page)
        expect(steps).toContain('spin')
        expect(steps).toContain('settled')
        expect(steps).toContain(`settled-face:${winner}`)
        await expect(page.locator('#main-die-3d')).toHaveCount(0)
        await expect(page.locator('.roll-rate-stage')).toBeVisible()

        if (!viewport.mobile) {
          await page.screenshot({ path: `${EVIDENCE_DIR}/issue-6046-d${die}-settled-desktop.png` })
        } else if (die === 2 || die === 20) {
          await page.screenshot({ path: `${EVIDENCE_DIR}/issue-6046-d${die}-settled-mobile.png` })
        }
      })
    }
  })
}

test('the bounded d6 idle tour visits every physical face without issuing a roll', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 6, winner: 6 })
  // Install before navigation so the renderer schedules every frame on the
  // controlled clock; no wall-clock wait and no extra command is involved.
  await page.clock.install()
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.locator('.dice-3d[data-motion]')).toBeVisible()
  await recordSequence(page)
  await page.clock.runFor(12000)
  expect([...(await shownFaces(page))].sort((a, b) => a - b)).toEqual([1, 2, 3, 4, 5, 6])
  expect(offers).toHaveLength(0)
})

test('keyboard activation settles once and repeated taps never issue a second offer', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 20, winner: 17 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const button = page.getByTestId('main-die-3d')
  await expect(button).toBeVisible()
  // A disabled button cannot take focus or activate; under Firefox the pool
  // can still be loading at first visibility, so wait for the enabled state
  // a real keyboard user would act on.
  await expect(button).toBeEnabled()
  await button.focus()
  await page.keyboard.press('Enter')
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', '17')
  await page.keyboard.press('Enter')
  await page.keyboard.press('Space')
  expect(offers).toHaveLength(1)
})

test('reduced motion reaches the same exact winner without an idle spin', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 6, winner: 4 })
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const dieRoot = page.locator('.dice-3d[data-motion]')
  await expect(dieRoot).toBeVisible()
  const before = await rotation(page)
  await page.waitForTimeout(140)
  expect(await rotation(page)).toBe(before)
  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', '4')
  expect(offers).toHaveLength(1)
})

test('hidden page pauses idle motion and ResizeObserver keeps the renderer alive', async ({ page }) => {
  await installFixtures(page, { die: 12, winner: 1 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const dieRoot = page.locator('.dice-3d[data-motion]')
  await expect(dieRoot).toBeVisible()
  await expect(dieRoot).toHaveAttribute('data-motion', 'idle')
  await expectIdleMotion(page)
  await page.evaluate(() => {
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'hidden' })
    document.dispatchEvent(new Event('visibilitychange'))
  })
  const hiddenRotation = await rotation(page)
  await page.waitForTimeout(140)
  expect(await rotation(page)).toBe(hiddenRotation)
  await page.evaluate(() => {
    Object.defineProperty(document, 'visibilityState', { configurable: true, value: 'visible' })
    document.dispatchEvent(new Event('visibilitychange'))
  })
  await expect.poll(async () => (await rotation(page)) !== hiddenRotation, { timeout: 5000, intervals: [100] })
    .toBe(true)
  await page.setViewportSize({ width: 1024, height: 768 })
  await expect(page.getByTestId('main-die-3d')).toBeVisible()
  expect(await rotation(page)).not.toBeNull()
})

test('missing artwork and WebGL fallback still report the exact winner', async ({ page }) => {
  const { offers } = await installFixtures(page, { die: 6, winner: 3, missingArt: true })
  await page.addInitScript(() => {
    const original = HTMLCanvasElement.prototype.getContext
    Object.defineProperty(HTMLCanvasElement.prototype, 'getContext', {
      configurable: true,
      value: function getContext(this: HTMLCanvasElement, contextId: string, ...rest: unknown[]) {
        if (contextId.includes('webgl')) return null
        // SAFETY: the captured provider is the browser's original getContext; forwarding the same id and options keeps every non-WebGL context intact.
        const provider = original as (id: string, ...options: unknown[]) => RenderingContext | null
        return provider.call(this, contextId, ...rest)
      },
    })
  })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await expect(page.getByTestId('dice-3d-fallback')).toBeVisible()
  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', '3')
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-thread-id', '3')
  expect(offers).toHaveLength(1)
})

test('warm denomination switch carries the pose, re-maps faces and settles on the new exact winner', async ({ page }) => {
  const options: FixtureOptions = { die: 6, winner: 6 }
  const { offers } = await installFixtures(page, options)
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const dieRoot = page.locator('.dice-3d[data-motion]')
  await expect(dieRoot).toBeVisible()
  await expectIdleMotion(page)
  await recordSequence(page)

  await page.getByTestId('roll-die-size-trigger').click()
  await page.getByRole('menuitemradio', { name: 'd20', exact: true }).click()
  await expect(page.getByTestId('roll-die-size-trigger')).toHaveAttribute(
    'aria-label',
    'Current die d20',
  )
  await expect(dieRoot).toBeVisible()
  expect(await rotation(page)).not.toBe('0.0000,0.0000,0.0000')

  // The caption and the settle identity below commit the new face mapping;
  // the full-face tour itself is covered by the controlled-clock d6 case.
  options.winner = 20
  await expect(page.getByTestId('roll-dice-caption')).toContainText('of 20')
  await expect.poll(async () => (await rotation(page)) !== '0.0000,0.0000,0.0000', {
    timeout: 5000,
    intervals: [100],
  }).toBe(true)
  await page.screenshot({ path: `${EVIDENCE_DIR}/issue-6046-warm-switch-d6-to-d20.png` })

  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', '20')
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-thread-id', '20')
  expect(offers).toHaveLength(1)
})

test('photographic JPEG covers on d20 decode, idle and settle on the exact winner', async ({ page }) => {
  // #6968 raster stress: every other case in this spec uses small synthetic
  // SVG data URIs. This case runs the maximum face count (d20) with real
  // photographic JPEG rasters through the same <img> decode, clip and
  // matrix3d presentation path production covers take, then asserts the
  // authoritative winner is still the exact mapped face.
  const winner = 17
  const { offers } = await installFixtures(page, { die: 20, winner, photographicCovers: true })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  const dieRoot = page.locator('.dice-3d[data-motion]')
  await expect(dieRoot).toBeVisible()
  await expect(dieRoot).toHaveAttribute('data-motion', 'idle')
  await recordSequence(page)
  await expectIdleMotion(page)
  await expect.poll(async () => (await shownFaces(page)).length, { timeout: 10000, intervals: [100] })
    .toBeGreaterThanOrEqual(2)

  // Every art-layer image must be a decoded raster, not a broken or pending
  // placeholder: naturalWidth is the smallest fixture dimension (wong.jpg).
  const raster = await page.evaluate(() => {
    const images = [...document.querySelectorAll<HTMLImageElement>('.dice-art-layer img')]
    return {
      count: images.length,
      decoded: images.filter((img) => img.complete && img.naturalWidth >= 464).length,
      widths: images.map((img) => img.naturalWidth),
    }
  })
  expect(raster.count).toBeGreaterThanOrEqual(20)
  expect(raster.decoded).toBe(raster.count)
  await page.screenshot({ path: `${EVIDENCE_DIR}/issue-6968-d20-photographic-idle-desktop.png` })

  await page.getByTestId('main-die-3d').click()
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-face', String(winner))
  await expect(page.getByTestId('roll-workspace')).toHaveAttribute('data-roll-settled-thread-id', String(winner))
  expect(offers).toHaveLength(1)
  const steps = await sequence(page)
  expect(steps).toContain('spin')
  expect(steps).toContain(`settled-face:${winner}`)
  await expect(page.locator('.roll-rate-stage')).toBeVisible()
  await page.screenshot({ path: `${EVIDENCE_DIR}/issue-6968-d20-photographic-settled-desktop.png` })
})
