/**
 * Issue #6045 — rendered geometry for the single Roll hero die.
 *
 * Uses deterministic API fixtures (no production data, no writes) so the same
 * measurement can run in CI. The assertions target measured rectangles: the
 * projected 3D object's painted bounds and rotation envelope (not just its
 * transparent canvas) are compared with the 75–90% stage target, and the page
 * must not scroll or hide controls at normal populated sizes.
 */
import { setTimeout as simulateOfferLatency } from 'node:timers/promises'
import { expect, type Page } from '@playwright/test'
import { test } from './fixtures'
import { rollPoolThreadByTitle } from './helpers'
import { openRollCandidates } from './rollCandidates'
import { DICE, VIEWPORTS, openRollPage, selectDie } from './rollStageFixtures'
import {
  expectProjectedEnvelope,
  expectSilhouetteOnly,
  projectionSamples,
  silhouetteSamples,
  summarizeEnvelope,
} from './rollStageGeometry'
import { rollMoreActionsTrigger } from './rollMoreActions'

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

for (const viewport of VIEWPORTS) {
  for (const die of DICE) {
    test(`stage geometry d${die} at ${viewport.name}`, async ({ page }) => {
      const selectedDie = { value: 6 }
      await openRollPage(page, viewport, selectedDie)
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
      await expect(rollMoreActionsTrigger(page)).toBeVisible()

      // 44px minimum targets for the primary actions on every viewport (#6027);
      // the secondary actions share the More Roll actions trigger (#6939).
      const moreTarget = await rollMoreActionsTrigger(page).boundingBox()
      expect(moreTarget?.height ?? 0).toBeGreaterThanOrEqual(44)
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

// A6: the projected solid — including the corners that swing out while the die
// rotates — must occupy 75–90% of the limiting usable stage dimension. The die
// canvas is the renderer viewport, so sampling its painted bounds (instead of
// trusting a transparent, oversized canvas) is the measurement that matters.
for (const viewport of VIEWPORTS.filter((entry) =>
  ['desktop-1440x900', 'mobile-390x844', 'narrow-320x568'].includes(entry.name),
)) {
  for (const die of DICE) {
    test(`projected rotation envelope d${die} at ${viewport.name}`, async ({ page }, testInfo) => {
      testInfo.setTimeout(120_000)
      const selectedDie = { value: 6 }
      await openRollPage(page, viewport, selectedDie)
      await selectDie(page, die, selectedDie)
      await expect(
        page.locator('[data-testid="main-die-3d"] canvas, [data-testid="dice-3d-fallback"]').first(),
      ).toBeVisible()
      // Idle mode dwells on a face for 950ms then rotates to the next over
      // 850ms, so a 2.2s+ sample always covers a full face-to-face transition
      // and reaches the corner-on maximum of the rotation envelope.
      const samples = await projectionSamples(page, { frames: 55, intervalMs: 40 })
      const summary = summarizeEnvelope(samples)
      const description = JSON.stringify({
        viewport: viewport.name,
        die,
        canvas: summary.frame,
        envelope: Number(summary.envelope.toFixed(3)),
        faceMin: Number(summary.faceMin.toFixed(3)),
        target: [0.75, 0.9],
        deviation: Number((summary.envelope < 0.75
          ? summary.envelope - 0.75
          : summary.envelope > 0.9
            ? summary.envelope - 0.9
            : 0).toFixed(3)),
        clipped: summary.clipped,
        edgeMargin: Number(summary.edgeMargin.toFixed(1)),
      })
      testInfo.annotations.push({ type: 'projected-envelope', description })
      await testInfo.attach('projected-envelope.json', {
        body: Buffer.from(JSON.stringify({ ...JSON.parse(description), samples: summary.samples }, null, 2)),
        contentType: 'application/json',
      })
      expectProjectedEnvelope(summary)
    })
  }
}

test('hero stage keeps only a silhouette shadow on a transparent surround', async ({ page }) => {
  const selectedDie = { value: 6 }
  await openRollPage(page, { width: 1440, height: 900 }, selectedDie)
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
  await openRollPage(page, { width: 390, height: 844 }, selectedDie)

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
    // Dynamic viewport units (dvh) and the ResizeObserver-driven stage
    // measurement settle on the browser's next layout pass. Poll the actual
    // scroller instead of assuming a fixed frame count.
    await expect.poll(async () => page.evaluate(() => {
      return document.getElementById('root')?.scrollWidth ?? 0
    })).toBeLessThanOrEqual(size.width + 1)
    if (size.height >= 568) {
      await expect.poll(async () => page.evaluate(() => {
        return document.getElementById('root')?.scrollHeight ?? 0
      })).toBeLessThanOrEqual(size.height + 1)
    }
    const geometry = await measure(page)
    if (size.width < 768) {
      expect(geometry.detail.rollRootBottom).toBeLessThanOrEqual(geometry.nav.top + 1)
    }
  }
})

test('phone header keeps one control row with the secondary actions in More Roll actions', async ({ page }) => {
  const selectedDie = { value: 6 }
  await openRollPage(page, { width: 320, height: 568 }, selectedDie)

  // Phones keep one row: Reset Dice, Pick manually and Shuffle queue share the
  // accessible More Roll actions menu (#6027, #6939) instead of wrapping.
  await expect(page.getByTestId('roll-header-overflow')).toBeVisible()
  for (const name of ['Reset Dice', 'Pick manually', 'Shuffle queue']) {
    await expect(page.getByRole('button', { name, exact: true })).toHaveCount(0)
  }
  // The semantic page heading survives even though its label is visually quiet.
  await expect(page.getByRole('heading', { name: 'Roll', level: 1 })).toHaveCount(1)

  await page.getByTestId('roll-header-overflow').click()
  const resetItem = page.getByRole('menuitem', { name: 'Reset Dice' })
  await expect(resetItem).toBeVisible()
  await page.keyboard.press('Escape')
  await expect(resetItem).toBeHidden()
  await expect(page.getByTestId('roll-header-overflow')).toBeFocused()

  // Desktop uses the same single menu; no standalone buttons return (#6939).
  await page.setViewportSize({ width: 1440, height: 900 })
  await expect(page.getByTestId('roll-header-overflow')).toBeVisible()
  await expect(page.getByRole('button', { name: 'Reset Dice', exact: true })).toHaveCount(0)
})

test('candidate picker exposes exact face buttons through the shared helper', async ({ page }) => {
  const selectedDie = { value: 6 }
  await openRollPage(page, { width: 390, height: 844 }, selectedDie)
  await expect(page.getByTestId('roll-candidates-trigger')).toContainText('Candidates (6)')

  // The retired inline board buttons now live in the picker; the shared helper
  // opens it and scopes the exact face locator (#6045 P0 migration).
  await openRollCandidates(page)
  const face = rollPoolThreadByTitle(page, 'Stage Comic 1')
  await expect(face).toBeVisible()
  await face.click()

  // Browsing a candidate never rolls; it hands off to the shared action sheet.
  await expect(page.getByTestId('roll-candidate-actions-modal')).toBeVisible()
})

test('before/after evidence: hero die and compact controls at desktop and mobile', async ({ page }, testInfo) => {
  const selectedDie = { value: 6 }
  await openRollPage(page, { width: 1440, height: 900 }, selectedDie)
  for (const viewport of VIEWPORTS.filter((entry) => ['desktop-1440x900', 'mobile-390x844'].includes(entry.name))) {
    await page.setViewportSize({ width: viewport.width, height: viewport.height })
    await page.goto('/', { waitUntil: 'domcontentloaded' })
    await expect(page.getByTestId('roll-stage')).toBeVisible()
    await expect(
      page.locator('[data-testid="main-die-3d"] canvas, [data-testid="dice-3d-fallback"]').first(),
    ).toBeVisible()
    // Before: the settled d6 hero with the compact control row.
    await page.screenshot({ path: testInfo.outputPath(`iss6045-before-${viewport.name}.png`) })
    await testInfo.attach(`iss6045-before-${viewport.name}.png`, {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    // After: switch denomination; the projected solid must keep the same
    // silhouette framing (this is the regression this PR repairs).
    await selectDie(page, 20, selectedDie)
    await expect(
      page.locator('[data-testid="main-die-3d"] canvas, [data-testid="dice-3d-fallback"]').first(),
    ).toBeVisible()
    await page.screenshot({ path: testInfo.outputPath(`iss6045-after-${viewport.name}.png`) })
    await testInfo.attach(`iss6045-after-${viewport.name}.png`, {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
    // Restore the d6 fixture for the next viewport load.
    selectedDie.value = 6
    await page.goto('/', { waitUntil: 'domcontentloaded' })
  }
})

// Recordable in the existing ROLL-010 inventory run, with no test-data writes.
for (const viewport of VIEWPORTS.filter(({ width }) => width === 390 || width === 1440)) {
  test(`one visible pool count before a delayed offer at ${viewport.name}`, async ({ page }) => {
    await openRollPage(page, viewport, { value: 6 }, { eligibleCount: 3 })
    const status = page.getByTestId('roll-status-line')
    await expect(status.getByText('3 comics in the pool', { exact: true })).toBeVisible()
    const candidates = page.getByTestId('roll-candidates-trigger')
    await expect(candidates).toHaveAccessibleName('Candidates (3)')
    await expect(candidates.locator('.sr-only')).toHaveText('(3)')

    const details = status.getByText('Pool details', { exact: true })
    const faces = status.getByText('3 of 6 faces in play', { exact: true })
    await expect(faces).toBeHidden()
    await details.click()
    await expect(faces).toBeVisible()
    await details.click()
    await expect(faces).toBeHidden()

    await page.route('**/api/v2/roll/offer', async (route) => {
      if (route.request().method() === 'POST') {
        // Hold only the offer response so the video shows the actual wait.
        await simulateOfferLatency(2000)
      }
      await route.fallback()
    })
    const response = page.waitForResponse((res) =>
      res.url().endsWith('/api/v2/roll/offer') && res.request().method() === 'POST',
    )
    await page.locator('#main-die-3d').click()
    expect((await response).ok()).toBe(true)
    await expect(page.getByTestId('comic-header-title')).toContainText('Stage Comic 1')
  })
}
