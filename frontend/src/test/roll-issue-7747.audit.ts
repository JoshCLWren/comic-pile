import type * as THREE from 'three'
import { test, expect } from './fixtures'
import { openRollPage, FIXTURE_COVER_URL } from './rollStageFixtures'

type Sample = { phase: string; distance: number; fov: number }
declare global { interface Window { heroLensSamples?: Sample[]; heroLanded?: { face: string | null; issue: string | null } } }
type Scene = { isScene: true; onAfterRender: (r: THREE.WebGLRenderer, s: Scene, c: THREE.PerspectiveCamera) => void }

function observeLens() {
  const hooks = new EventTarget()
  window.__THREE_DEVTOOLS__ = hooks
  window.heroLensSamples = []
  hooks.addEventListener('observe', event => {
    if (!(event instanceof CustomEvent) || !event.detail?.isScene) return
    const scene: Scene = event.detail
    const previous = scene.onAfterRender
    scene.onAfterRender = function (renderer, drawn, camera) {
      previous.call(this, renderer, drawn, camera)
      const die = renderer.domElement.closest('[data-testid="main-die-3d"] .dice-3d')
      if (!die) return
      const phase = die.getAttribute('data-motion')
      if (!phase || !window.heroLensSamples) return
      window.heroLensSamples.push({ phase, distance: camera.position.z, fov: camera.fov })
    }
  })
}

for (const sides of [2, 4, 20]) {
  test(`#7747 d${sides} keeps its hero lens from idle through settlement`, async ({ page }, info) => {
    const viewport = page.viewportSize()
    if (!viewport) throw new Error('An audit viewport is required')
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await page.clock.install({ time: new Date('2026-01-01T00:00:00Z') })
    await page.addInitScript(observeLens)
    await openRollPage(page, viewport, { value: sides }, { coverUrl: FIXTURE_COVER_URL,
      offers: [{ threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1', result: 1, dieSize: sides }] })
    const trigger = page.getByTestId('main-die-3d')
    const mesh = trigger.locator('.dice-3d')
    await expect(mesh.locator('img[data-die-face="1"][data-state="loaded"]')).toHaveCount(1)
    await expect(mesh).toHaveAttribute('data-motion', 'idle')
    await page.clock.pauseAt(new Date('2026-01-01T00:10:00Z'))
    await page.evaluate(() => { window.heroLensSamples = [] })
    await page.clock.runFor(4800)
    expect(await page.evaluate(() => window.heroLensSamples?.filter(s => s.phase === 'idle').length ?? 0))
      .toBeGreaterThan(1)
    // Register after the fixture handler so the real POST stays pending until
    // the test explicitly releases it. Non-POST requests pass straight through.
    let releaseOffer!: () => void
    const offerGate = new Promise<void>(resolve => { releaseOffer = resolve })
    let markRequested!: () => void
    const requested = new Promise<void>(resolve => { markRequested = resolve })
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') {
        markRequested()
        await offerGate
      }
      await route.fallback()
    })
    // The winning id is committed by React after the final Three frame. Observe
    // it independently of that frame, before the result screen unmounts the die.
    await mesh.evaluate(die => {
      const observer = new MutationObserver(() => {
        const issue = die.getAttribute('data-settled-issue-id')
        if (!issue) return
        window.heroLanded = { issue, face: die.getAttribute('data-settled-face') }
        observer.disconnect()
      })
      observer.observe(die, { attributes: true, attributeFilter: ['data-settled-issue-id', 'data-settled-face'] })
    })
    const response = page.waitForResponse(res => res.url().endsWith('/api/v2/roll/offer') && res.request().method() === 'POST')
    try {
      await trigger.click()
      await requested
      await page.clock.runFor(2000)
      expect(await page.evaluate(() => window.heroLensSamples?.some(s => s.phase === 'tumble'))).toBe(true)
    } finally {
      releaseOffer()
    }
    await response
    for (let step = 0; step < 20 && !await page.evaluate(() => !!window.heroLanded); step++) {
      await page.clock.runFor(250)
    }
    expect(await page.evaluate(() => window.heroLanded)).toEqual({ issue: '10', face: '1' })
    const result = page.getByRole('heading', { name: 'Stage Comic 1 #1' })
    // Step through the post-landing hold before React switches to the reader.
    for (let step = 0; step < 20 && !await result.isVisible(); step++) {
      await page.clock.runFor(250)
    }
    await expect(result).toBeVisible()
    const samples = await page.evaluate(() => window.heroLensSamples ?? [])
    await info.attach('actual-hero-lens', { body: JSON.stringify({ sides, viewport, samples }), contentType: 'application/json' })
    for (const phase of ['idle', 'tumble', 'spin', 'settled']) expect(samples.some(s => s.phase === phase), phase).toBe(true)
    const idle = samples.find(s => s.phase === 'idle')
    expect(idle?.distance).toBe(7)
    expect(idle?.fov).toBeLessThan(30)
    for (const sample of samples.filter(s => s.phase !== 'target')) {
      // The camera only leaves its place for a throw (#7522); the lens never changes.
      if (sample.phase === 'idle') expect(sample.distance).toBe(idle?.distance)
      expect(sample.fov).toBeCloseTo(idle?.fov ?? 0, 3)
    }
  })
}
