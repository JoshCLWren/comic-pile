import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'

const cover = 'https://cover.example.test/7530/upright.svg'
const CLOCK_START = new Date('2026-01-01T00:00:00Z')
const CLOCK_PAUSED = new Date('2026-01-01T00:10:00Z')

for (const viewport of [{ width: 390, height: 844 }, { width: 1440, height: 900 }]) {
  test(`#7530 settles the d20 with readable winning art at ${viewport.width}px`, async ({ page }, info) => {
    // Stop the fake clock before the roll and drive the throw only with
    // clock.runFor. The offer stays pending on a promise the test releases,
    // so no wall-clock sleep decides when the response lands.
    await page.clock.install({ time: CLOCK_START })
    await page.route(cover, route => route.fulfill({
      contentType: 'image/svg+xml',
      body: '<svg xmlns="http://www.w3.org/2000/svg" width="240" height="320">'
        + '<rect width="240" height="320" fill="#fae6ad"/><path d="M15 90V40l-12 15m12-15 12 15" fill="none" stroke="#251718" stroke-width="6"/>'
        + '<text x="35" y="65" font-size="24">COVER UP</text><text x="60" y="170" font-size="48">R7</text></svg>',
    }))
    let releaseOffer: () => void = () => {}
    const offerReleased = new Promise<void>((resolve) => { releaseOffer = resolve })
    await page.route('**/api/v2/roll/offer', async route => {
      if (route.request().method() === 'POST') await offerReleased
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
    await page.clock.pauseAt(CLOCK_PAUSED)
    for (let frame = 0; frame < 60 && await mesh.getAttribute('data-motion') !== 'idle'; frame++) {
      await page.clock.runFor(16)
    }
    await trigger.evaluate(el => el.addEventListener('click', () => {
      document.documentElement.dataset.rollStartedAt = String(performance.now())
    }, { once: true }))
    const offerRequest = page.waitForRequest((request) =>
      request.method() === 'POST' && new URL(request.url()).pathname === '/api/v2/roll/offer',
    )
    const offerResponse = page.waitForResponse((response) =>
      response.request().method() === 'POST' && new URL(response.url()).pathname === '/api/v2/roll/offer',
    )
    await trigger.evaluate(el => {
      if (!(el instanceof HTMLElement)) throw new Error('Missing die trigger')
      el.click()
    })
    await offerRequest
    await page.clock.runFor(2000)
    releaseOffer()
    await offerResponse
    const winner = mesh.locator('img[data-die-face="7"]')
    for (let frame = 0; frame < 120; frame++) {
      const settled = await mesh.getAttribute('data-settled-face') === '7'
        && await mesh.getAttribute('data-settled-issue-id') === '70'
      if (settled) break
      await page.clock.runFor(16)
    }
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

    await expect(mesh).toHaveAttribute('data-settled-face', '7')
    const file = `settled-d20-${viewport.width}.png`
    const path = info.outputPath(file)
    await page.screenshot({ path })
    await expect(mesh).toBeVisible()
    await info.attach(file, { path, contentType: 'image/png' })
  })
}
