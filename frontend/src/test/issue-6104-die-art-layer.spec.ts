/**
 * Issue #6104: die cover art is a DOM layer of plain <img> elements projected
 * with CSS matrix3d, so it never needs cross-origin pixels. The dice playground
 * supplies deterministic mocked covers; this checks a d4 and a d6 in a real
 * browser: every covered face has an <img>, the facing one is positioned with a
 * transform, and no image proxy is hit. Frame-by-frame following is covered by
 * the Dice3D.art vitest suite.
 */
import { expect, test } from '@playwright/test'
import path from 'node:path'

for (const sides of [4, 6]) {
  test(`d${sides} covers render as projected <img> elements with no proxy request`, async ({ page }) => {
    const proxyRequests: string[] = []
    page.on('request', (request) => {
      if (request.url().includes('/images/proxy')) proxyRequests.push(request.url())
    })

    await page.goto(`/dice-playground.html?fixture=art&sides=${sides}&face=1&pool=full&stage=large`)
    const dieRoot = page.locator('[data-testid="dice-playground-canvas"] .dice-3d[data-art-ready]')
    await expect(dieRoot).toHaveAttribute('data-art-ready', 'true')

    const images = dieRoot.locator('.dice-art-layer img')
    await expect(images).toHaveCount(sides)
    const sources = await images.evaluateAll((nodes) => nodes.map((node) => node.getAttribute('src') ?? ''))
    expect(new Set(sources).size).toBe(sides)

    const visible = dieRoot.locator('.dice-art-layer img[style*="visibility: visible"]')
    await expect(visible.first()).toHaveAttribute('style', /matrix3d\(/)
    await expect(visible.first()).toHaveJSProperty('complete', true)

    await dieRoot.screenshot({
      path: path.resolve(process.cwd(), '../docs/evidence', `issue-6104-d${sides}-art-layer.png`),
    })
    expect(proxyRequests).toEqual([])
  })
}
