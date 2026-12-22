import { writeFile } from 'node:fs/promises'
import type * as THREE from 'three'
import { expect, test } from './fixtures'
import { DICE, FIXTURE_COVER_URL, openRollPage } from './rollStageFixtures'

type Frame = { t: number; x: number; y: number; margin: number; q: [number, number, number, number] }
type ObservedScene = { isScene: true; children: (THREE.Mesh & { isMesh?: boolean })[],
  onAfterRender: (r: THREE.WebGLRenderer, s: ObservedScene, c: THREE.PerspectiveCamera) => void }
declare global { interface Window { __THREE_DEVTOOLS__?: EventTarget; idleFrames?: Frame[] } }

const CLOCK_START = new Date('2026-01-01T00:00:00Z')
const CLOCK_PAUSED = new Date('2026-01-01T00:10:00Z')
const IDLE_SAMPLE_MS = 60_000

// Observe the real renderer's scene after drawing. No production diagnostic, proxy
// shape or camera-position-only reading can mask an optical shift in this check.
function observeDieFrames() {
  const hooks = new EventTarget()
  window.__THREE_DEVTOOLS__ = hooks
  window.idleFrames = []
  hooks.addEventListener('observe', event => {
    if (!(event instanceof CustomEvent) || !event.detail?.isScene) return
    const scene: ObservedScene = event.detail
    const previous = scene.onAfterRender
    scene.onAfterRender = function (renderer, renderedScene, camera) {
      previous.call(this, renderer, renderedScene, camera)
      const canvas = renderer.domElement
      const root = canvas.closest('[data-testid="main-die-3d"] .dice-3d')
      if (root?.getAttribute('data-motion') !== 'idle') return
      const mesh = scene.children.find(o => o.isMesh)
      if (!mesh || !window.idleFrames) return
      const t = performance.now(), last = window.idleFrames.at(-1)
      if (last && t - last.t < 180) return
      const bounds = canvas.getBoundingClientRect(), stage = root.getBoundingClientRect()
      const left = Math.max(bounds.left, stage.left), right = Math.min(bounds.right, stage.right)
      const top = Math.max(bounds.top, stage.top), bottom = Math.min(bounds.bottom, stage.bottom)
      const point = mesh.position.clone(), world = mesh.matrixWorld
      function project() {
        point.applyMatrix4(world).project(camera)
        return [bounds.left + (point.x + 1) * bounds.width / 2, bounds.top + (1 - point.y) * bounds.height / 2]
      }
      point.set(0, 0, 0)
      const [x, y] = project()
      const vertices = mesh.geometry.getAttribute('position')
      let margin = Infinity
      for (let i = 0; i < vertices.count; i++) {
        point.fromBufferAttribute(vertices, i)
        const [vx, vy] = project()
        margin = Math.min(margin, vx - left, right - vx, vy - top, bottom - vy)
      }
      const q = mesh.quaternion
      window.idleFrames.push({ t, x, y, margin, q: [q.x, q.y, q.z, q.w] })
    }
  })
}

for (const viewport of [{ width: 390, height: 600 }, { width: 1440, height: 900 }]) {
  for (const sides of (viewport.width === 390 ? DICE : [4, 20])) {
    test(`idle d${sides} fixed pivot and framing at ${viewport.width}px`, async ({ page }, info) => {
      test.setTimeout(200000)
      await page.emulateMedia({ reducedMotion: 'no-preference' })
      // Normal CI samples an entire minute of rendered idle frames using
      // Playwright's clock; evidence recordings use wall time so playback
      // shows the true pace.
      const wallTime = process.env.DIE_IDLE_REAL_TIME === '1'
      if (!wallTime) await page.clock.install({ time: CLOCK_START })
      let offers = 0
      let releaseOffer: (() => void) | undefined
      const offerGate = new Promise<void>((resolve) => { releaseOffer = resolve })
      await page.route('**/api/v2/roll/offer', async route => {
        offers++
        await offerGate
        await route.fallback()
      })
      await page.addInitScript(observeDieFrames)
      await openRollPage(page, viewport, { value: sides }, { coverUrl: FIXTURE_COVER_URL })
      const die = page.getByTestId('main-die-3d').locator('.dice-3d')
      // The initial target pose must actually settle before the idle measurement.
      await expect(die).toHaveAttribute('data-motion', 'idle', { timeout: 60000 })
      await expect(page.getByTestId('roll-die-size-trigger')).toContainText(`d${sides}`)
      await expect.poll(() => page.evaluate(() => window.idleFrames?.length ?? 0)).toBeGreaterThan(1)
      if (!wallTime) await page.clock.pauseAt(CLOCK_PAUSED)
      await page.evaluate(() => { window.idleFrames = [] })
      const elapsedMs = () => page.evaluate(() => {
        const frames = window.idleFrames ?? []
        return frames.length > 1 ? frames[frames.length - 1].t - frames[0].t : 0
      })
      if (wallTime) {
        await expect.poll(elapsedMs, { timeout: 105000, intervals: [500] }).toBeGreaterThanOrEqual(IDLE_SAMPLE_MS)
      } else {
        // Advance the paused clock in bounded chunks; runFor fires every
        // animation frame, so the observer samples steady idle motion without
        // waiting on wall time.
        for (let step = 0; step < 90 && await elapsedMs() < IDLE_SAMPLE_MS; step++) {
          await page.clock.runFor(1000)
        }
      }
      const rows = await page.evaluate(() => window.idleFrames ?? [])
      releaseOffer?.()
      const first = rows[0], elapsed = (rows[rows.length - 1].t - first.t) / 1000
      let arc = 0
      for (let i = 1; i < rows.length; i++) {
        const previous = rows[i - 1].q
        const dot = rows[i].q.reduce((sum, value, j) => sum + value * previous[j], 0)
        arc += 2 * Math.acos(Math.min(1, Math.abs(dot)))
      }
      const summary = { sides, viewport, elapsed, samples: rows.length, degPerSec: arc * 180 / Math.PI / elapsed,
        driftPx: Math.max(...rows.map(r => Math.hypot(r.x - first.x, r.y - first.y))),
        marginPx: Math.min(...rows.map(r => r.margin)) }
      const path = info.outputPath('idle-trace.json')
      await writeFile(path, JSON.stringify({ ...summary, rows }))
      await info.attach('idle-trace.json', { path, contentType: 'application/json' })
      expect(offers).toBe(0) // Watching an idle die must not start a roll.
      expect(elapsed).toBeGreaterThanOrEqual(60)
      expect(rows.length).toBeGreaterThan(20)
      expect(summary.marginPx, JSON.stringify(summary)).toBeGreaterThan(0)
      expect(summary.driftPx, JSON.stringify(summary)).toBeLessThanOrEqual(0.5)
      expect(summary.degPerSec, JSON.stringify(summary)).toBeGreaterThan(sides === 2 ? 1 : 35)
      if (sides !== 2) expect(summary.degPerSec).toBeLessThan(45)
    })
  }
}
