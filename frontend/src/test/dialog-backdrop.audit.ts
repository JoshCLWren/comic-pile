import { expect, test } from './fixtures'
import { openRollPage } from './rollStageFixtures'
import { openRollCandidates } from './rollCandidates'

test('the page stays visible, dimmed, behind an open dialog', async ({ page }, info) => {
  const viewport = info.project.name.includes('phone')
    ? { width: 390, height: 700 }
    : { width: 1440, height: 900 }
  await openRollPage(page, viewport)
  await openRollCandidates(page)
  await page
    .getByTestId('roll-candidates-dialog')
    .getByRole('button', { name: /^Die face 1:/ })
    .click()
  await expect(page.getByTestId('roll-candidate-actions-modal')).toBeVisible()

  // Every full-window layer above the page, as the browser paints it.
  const layers = await page.evaluate(() => {
    const context = document.createElement('canvas').getContext('2d', { willReadFrequently: true })
    if (!context) throw new Error('2D canvas unavailable')
    return [...document.querySelectorAll('[data-overlay-root="true"] *')]
      .filter((element) => {
        const box = element.getBoundingClientRect()
        return box.width >= window.innerWidth && box.height >= window.innerHeight
      })
      .map((element) => {
        const style = getComputedStyle(element)
        context.clearRect(0, 0, 1, 1)
        context.fillStyle = style.backgroundColor
        context.fillRect(0, 0, 1, 1)
        return {
          opacity: context.getImageData(0, 0, 1, 1).data[3] / 255,
          border: style.borderTopWidth,
          radius: style.borderTopLeftRadius,
        }
      })
  })

  expect(layers.some((layer) => layer.opacity > 0), 'a backdrop dims the page').toBe(true)
  for (const layer of layers) {
    expect(layer.opacity, 'no layer hides the page').toBeLessThan(1)
    expect(layer).toMatchObject({ border: '0px', radius: '0px' })
  }
})
