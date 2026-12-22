import { setTimeout as delay } from 'node:timers/promises'
import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const cover = 'https://cover.example.test/7530/upright.svg'

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`#7530 settles the d20 with readable winning art at ${viewport.width}px`, async ({ page }, info) => {
    // Run at normal speed until the real settle lands, then freeze the clock
    // for capture on slow renderers. A wide margin keeps the pause target ahead
    // of real-time drift between capture and pause.
    await page.clock.install()
    await page.route(cover, route => route.fulfill({
      contentType: 'image/svg+xml',
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="240" height="320">'
        + '<rect width="240" height="320" fill="#fae6ad"/><path d="M15 90V40l-12 15m12-15 12 15" fill="none" stroke="#251718" stroke-width="6"/>'
        + '<text x="35" y="65" font-size="24">COVER UP</text><text x="60" y="170" font-size="48">R7</text></svg>',
    }))
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') await delay(2000)
      await route.fallback()
    })
    await openRollPage(page, viewport, { value: 20 }, {
      coverUrl: cover,
      offers: [{ threadId: 7, issueId: 70, title: 'Stage Comic 7', issueNumber: '1', result: 7, dieSize: 20 }],
    })
    const trigger = page.getByTestId('main-die-3d')
    const mesh = trigger.locator('.dice-3d')
    await expect(mesh.locator('img[data-die-face="7"][data-state="loaded"]')).toHaveCount(1)
    await expect(trigger).toBeEnabled()
    await trigger.evaluate(el => el.addEventListener('click', () => {
      document.documentElement.dataset.rollStartedAt = String(performance.now())
    }, { once: true }))
    await trigger.click()
    const winner = mesh.locator('img[data-die-face="7"]')
    await expect(mesh).toHaveAttribute('data-settled-issue-id', '70')
    await expect(mesh).toHaveAttribute('data-settled-face', '7')
    const registration = await winner.evaluate(image => {
      const matrix = new DOMMatrix(getComputedStyle(image).transform)
      const project = (x: number, y: number) => {
        const p = matrix.transformPoint(new DOMPoint(x, y))
        return [p.x / p.w, p.y / p.w]
      }
      const origin = project(0, 0)
      const right = project(image.clientWidth, 0)
      const down = project(0, image.clientHeight)
      const dx = right[0] - origin[0], dy = right[1] - origin[1]
      const vx = down[0] - origin[0], vy = down[1] - origin[1]
      return { determinant: dx * vy - dy * vx, offUpright: Math.abs(Math.atan2(vx, vy)) * 180 / Math.PI,
        width: image.getBoundingClientRect().width, visibility: getComputedStyle(image).visibility,
        elapsed: performance.now() - Number(document.documentElement.dataset.rollStartedAt) }
    })
    expect(registration.visibility).toBe('visible')
    expect(registration.width).toBeGreaterThan(10)
    expect(registration.determinant).toBeGreaterThan(0)
    expect(registration.offUpright).toBeLessThanOrEqual(5)
    expect(registration.elapsed).toBeGreaterThanOrEqual(2000)
    await page.clock.pauseAt(new Date(await page.evaluate(() => Date.now()) + 60000))
    await expect(mesh).toHaveAttribute('data-settled-face', '7')
    const file = `settled-d20-${viewport.width}.png`
    const path = info.outputPath(file)
    await page.screenshot({ path })
    await expect(mesh).toBeVisible()
    await info.attach(file, { path, contentType: 'image/png' })
  })
}
