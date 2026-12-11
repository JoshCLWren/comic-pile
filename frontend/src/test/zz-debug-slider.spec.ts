import { expect } from '@playwright/test'
import { test } from './fixtures'
import { createThread, waitForQueueReady, SELECTORS } from './helpers'

test('debug slider visibility', async ({ authenticatedPage }) => {
  const page = authenticatedPage
  await createThread(page, { title: 'Debug Slider', issues_remaining: 2, total_issues: 2 })
  await page.goto('/queue', { waitUntil: 'domcontentloaded' })
  await waitForQueueReady(page)
  const row = page.locator(SELECTORS.threadList.threadItem).filter({ hasText: 'Debug Slider' })
  await row.getByRole('button', { name: 'Read & Rate', exact: true }).click()
  const panel = page.getByTestId('direct-read-issue-panel')
  const card = panel.getByRole('article', { name: 'Issue Debug Slider #1' })
  await card.getByRole('button', { name: 'Read now', exact: true }).click()
  await page.screenshot({ path: '/tmp/queue-panel-open.png', fullPage: true })
  const layout = await page.evaluate(() => {
    const panel = document.querySelector('[data-testid="direct-read-issue-panel"]')
    const chain: string[] = []
    let node: Element | null = panel
    let depth = 0
    while (node && depth < 14) {
      const cs = getComputedStyle(node)
      const r = node.getBoundingClientRect()
      chain.push(`${depth} ${node.tagName} cls="${String((node as HTMLElement).className).slice(0, 90)}" display=${cs.display} cols=${cs.gridTemplateColumns} rect=${Math.round(r.width)}x${Math.round(r.height)}@${Math.round(r.x)},${Math.round(r.y)}`)
      node = node.parentElement
      depth += 1
    }
    return chain.join('\n')
  })
  console.log(`LAYOUT_CHAIN\n${layout}`)
  const slider = card.getByRole('slider')
  await expect(slider).toBeAttached()
  const info = await slider.evaluate((el) => {
    const chain: string[] = []
    let node: Element | null = el
    let depth = 0
    while (node && depth < 16) {
      const cs = getComputedStyle(node)
      const r = node.getBoundingClientRect()
      chain.push(
        `${depth} ${node.tagName} cls="${String((node as HTMLElement).className).slice(0, 120)}" cols=${cs.gridTemplateColumns} rect=${Math.round(r.width)}x${Math.round(r.height)}`,
      )
      node = node.parentElement
      depth += 1
    }
    return chain.join('\n')
  })
  console.log(`SLIDER_CHAIN\n${info}`)
})
