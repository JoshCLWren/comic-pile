import { setTimeout as delay } from 'node:timers/promises'
import type * as THREE from 'three'
import { test, expect } from './fixtures'
import { openRollPage, FIXTURE_COVER_URL } from './rollStageFixtures'

type Sample = { phase: string; time: number; distance: number; fov: number }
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
      window.heroLensSamples.push({ phase, time: performance.now(), distance: camera.position.z, fov: camera.fov })
    }
  })
}

for (const sides of [2, 4, 20]) {
  test(`#7747 d${sides} keeps its hero lens from idle through settlement`, async ({ page }, info) => {
    const viewport = page.viewportSize()
    if (!viewport) throw new Error('An audit viewport is required')
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await page.addInitScript(observeLens)
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') await delay(2000)
      await route.fallback()
    })
    await openRollPage(page, viewport, { value: sides }, { coverUrl: FIXTURE_COVER_URL,
      offers: [{ threadId: 1, issueId: 10, title: 'Stage Comic 1', issueNumber: '1', result: 1, dieSize: sides }] })
    const trigger = page.getByTestId('main-die-3d')
    const mesh = trigger.locator('.dice-3d')
    await expect(mesh.locator('img[data-die-face="1"][data-state="loaded"]')).toHaveCount(1)
    await expect.poll(() => page.evaluate(() => {
      const idle = window.heroLensSamples?.filter(s => s.phase === 'idle') ?? []
      return idle.length > 1 ? idle[idle.length - 1].time - idle[0].time : 0
    }), { timeout: 30000 }).toBeGreaterThan(4500)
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
    await trigger.click()
    await expect.poll(() => page.evaluate(() => window.heroLanded), { timeout: 30000 })
      .toEqual({ issue: '10', face: '1' })
    await expect(page.getByRole('heading', { name: 'Stage Comic 1 #1' })).toBeVisible()
    const samples = await page.evaluate(() => window.heroLensSamples ?? [])
    await info.attach('actual-hero-lens', { body: JSON.stringify({ sides, viewport, samples }), contentType: 'application/json' })
    for (const phase of ['idle', 'tumble', 'spin', 'settled']) expect(samples.some(s => s.phase === phase), phase).toBe(true)
    const idle = samples.find(s => s.phase === 'idle')
    expect(idle?.distance).toBe(7)
    expect(idle?.fov).toBeLessThan(30)
    for (const sample of samples.filter(s => s.phase !== 'target')) {
      expect(sample.distance).toBe(idle?.distance)
      expect(sample.fov).toBeCloseTo(idle?.fov ?? 0, 3)
    }
  })
}
