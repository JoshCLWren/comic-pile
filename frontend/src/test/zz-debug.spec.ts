import { test } from './fixtures'
import { installFixtures } from './rollStageFixtures'

test('debug boot', async ({ page }) => {
  await installFixtures(page, { value: 6 } as never, {})
  page.on('console', (m) => console.log('CONSOLE', m.type(), m.text()))
  page.on('pageerror', (e) => console.log('PAGEERROR', e.message))
  page.on('requestfailed', (r) => console.log('REQFAIL', r.url(), r.failure()?.errorText))
  await page.setViewportSize({ width: 390, height: 844 })
  await page.goto('/', { waitUntil: 'domcontentloaded' })
  await page.waitForTimeout(3000)
  const html = await page.evaluate(() => document.body.innerHTML.slice(0, 500))
  console.log('HTML', html)
})
