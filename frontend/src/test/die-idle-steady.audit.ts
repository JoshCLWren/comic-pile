import { writeFile } from 'node:fs/promises'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

for (const viewport of [{ width: 390, height: 600 }, { width: 1440, height: 900 }]) {
  test(`idle d20 remains steady and inside the stage at ${viewport.width}px`, async ({ page }, info) => {
    await page.emulateMedia({ reducedMotion: 'no-preference' })
    await openRollPage(page, viewport, { value: 20 })
    const mesh = page.getByTestId('main-die-3d').locator('.dice-3d')
    await expect(mesh).toHaveAttribute('data-motion', 'idle')
    const trace = await mesh.evaluate(async el => {
      const source = el.querySelector('canvas')
      if (!source) throw new Error('Expected the real WebGL die')
      const copy = document.createElement('canvas')
      const context = copy.getContext('2d', { willReadFrequently: true })
      if (!context) throw new Error('Cannot sample the die silhouette')
      const rows: { centre: number; margin: number; position: string | null; rotation: string | null }[] = []
      const start = performance.now()
      let last = -Infinity, firstPaint = Infinity
      while (performance.now() - start < 45000 && (last - firstPaint < 10000 || rows.length < 15)) {
        await new Promise<void>(resolve => requestAnimationFrame(() => resolve()))
        if (rows.length && performance.now() - last < 120) continue
        last = performance.now()
        const box = source.getBoundingClientRect(), stage = el.getBoundingClientRect()
        copy.width = Math.min(192, Math.round(box.width))
        copy.height = Math.round(box.height)
        context.drawImage(source, 0, 0, copy.width, copy.height)
        const pixels = context.getImageData(0, 0, copy.width, copy.height).data
        let top = copy.height, bottom = -1, left = copy.width, right = -1
        for (let y = 0; y < copy.height; y++) for (let x = 0; x < copy.width; x++) {
          if (pixels[(y * copy.width + x) * 4 + 3] < 120) continue
          top = Math.min(top, y); bottom = Math.max(bottom, y)
          left = Math.min(left, x); right = Math.max(right, x)
        }
        // A blank drawing buffer must never masquerade as a steady die.
        if (bottom < top) continue
        if (!rows.length) firstPaint = last
        rows.push({ centre: box.top + (top + bottom + 1) * box.height / (2 * copy.height),
          margin: Math.min(top, copy.height - bottom - 1, left, copy.width - right - 1,
            box.top + top - stage.top, stage.bottom - box.top - bottom - 1),
          position: el.getAttribute('data-die-position'), rotation: el.getAttribute('data-die-rotation') })
      }
      return { rows, elapsed: last - firstPaint }
    })
    const centres = trace.rows.map(x => x.centre)
    const data = { elapsed: trace.elapsed, samples: centres.length, poses: new Set(trace.rows.map(x => x.rotation)).size,
      range: Math.max(...centres) - Math.min(...centres), margin: Math.min(...trace.rows.map(x => x.margin)) }
    const evidence = info.outputPath('idle-trace.json')
    await writeFile(evidence, JSON.stringify({ ...data, rows: trace.rows }))
    await info.attach('idle-trace.json', { path: evidence, contentType: 'application/json' })
    expect(data.elapsed).toBeGreaterThanOrEqual(10000)
    expect(data.samples).toBeGreaterThan(10)
    expect(data.poses).toBeGreaterThan(5)
    expect(trace.rows.every(x => x.position !== null)).toBe(true)
    expect(new Set(trace.rows.map(x => x.position)).size).toBe(1)
    expect(data.margin).toBeGreaterThan(0)
    expect(data.range, JSON.stringify(data)).toBeLessThan(2)
    await info.attach('idle-stage.png', { body: await page.screenshot(), contentType: 'image/png' })
  })
}
