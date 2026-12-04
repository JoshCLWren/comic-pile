import { expect, type Locator, type Page } from '@playwright/test'

type Rgb = [number, number, number]

interface CanvasSamples {
  background: Rgb
  corners: Rgb[]
  paintedRatio: number
}

/**
 * Sample the composited die canvas. The page background is opaque, so a
 * rectangular halo shows up as four corner pixels darker than the page; a
 * transparent stage keeps every corner at the page background while the centre
 * still paints the projected solid.
 */
async function readCanvasSamples(page: Page, canvas: Locator): Promise<CanvasSamples> {
  const pngBase64 = (await canvas.screenshot()).toString('base64')
  return page.evaluate(async (base64): Promise<CanvasSamples> => {
    const image = new Image()
    image.src = `data:image/png;base64,${base64}`
    await image.decode()
    const surface = document.createElement('canvas')
    surface.width = image.naturalWidth
    surface.height = image.naturalHeight
    const context = surface.getContext('2d')
    if (!context) throw new Error('Unable to decode the die canvas pixels')
    context.drawImage(image, 0, 0)
    const data = context.getImageData(0, 0, surface.width, surface.height).data
    const backgroundMatch = /rgba?\((\d+),\s*(\d+),\s*(\d+)/.exec(
      getComputedStyle(document.body).backgroundColor,
    )
    const background: Rgb = backgroundMatch
      ? [Number(backgroundMatch[1]), Number(backgroundMatch[2]), Number(backgroundMatch[3])]
      : [20, 23, 29]
    const pixel = (x: number, y: number): Rgb => {
      const index = (y * surface.width + x) * 4
      return [data[index], data[index + 1], data[index + 2]]
    }
    const corners: Rgb[] = [
      pixel(0, 0),
      pixel(surface.width - 1, 0),
      pixel(0, surface.height - 1),
      pixel(surface.width - 1, surface.height - 1),
    ]
    let sampled = 0
    let painted = 0
    for (let y = 0; y < surface.height; y += 4) {
      for (let x = 0; x < surface.width; x += 4) {
        sampled += 1
        const color = pixel(x, y)
        if (color.some((value, channel) => Math.abs(value - background[channel]) > 14)) {
          painted += 1
        }
      }
    }
    return { background, corners, paintedRatio: painted / sampled }
  }, pngBase64)
}

/** Sample five real animation frames, including the idle rotation. */
export async function silhouetteSamples(page: Page): Promise<CanvasSamples[]> {
  const canvas = page.locator('#main-die-3d canvas')
  await expect(canvas).toBeVisible()
  const samples: CanvasSamples[] = []
  for (let frame = 0; frame < 5; frame += 1) {
    await page.evaluate(
      () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())),
    )
    samples.push(await readCanvasSamples(page, canvas))
  }
  return samples
}

export function expectSilhouetteOnly(samples: CanvasSamples[]): void {
  for (const sample of samples) {
    for (const corner of sample.corners) {
      for (let channel = 0; channel < 3; channel += 1) {
        expect(Math.abs(corner[channel] - sample.background[channel])).toBeLessThanOrEqual(24)
      }
    }
    expect(sample.paintedRatio).toBeGreaterThan(0.08)
  }
}
