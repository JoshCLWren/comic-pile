/**
 * Issue #7129: the dice WebGL viewport must never exceed its drawing buffer.
 *
 * Three.js floors the canvas backing store (`floor(css * pixelRatio)`) but
 * rounds the GL viewport (`round(css * pixelRatio)`). At the reported
 * fractional devicePixelRatio (1.0909...) sizes like 350x480 floor to a
 * 381x523 buffer while the naive viewport rounds to 382x524, and Firefox
 * warns "Drawing to a destination rect smaller than the viewport rect" on
 * the draw. Chromium clamps silently, so this spec asserts the GL invariant
 * directly on the real renderer: viewport == drawing buffer, and the buffer
 * equals the floored CSS size times the clamped pixel ratio, on first paint
 * and after a resize.
 */
import { expect, test, type Page } from '@playwright/test'

const REPORTED_FRACTIONAL_DPR = 1.0909090909090908

interface CanvasGeometryState {
  dpr: number
  clientWidth: number
  clientHeight: number
  bufferWidth: number
  bufferHeight: number
  viewport: [number, number, number, number]
}

async function readGeometryState(page: Page): Promise<CanvasGeometryState> {
  const canvas = page.locator('[data-testid="dice-playground-canvas"] canvas')
  return canvas.evaluate((element: HTMLCanvasElement) => {
    const context = element.getContext('webgl2') ?? element.getContext('webgl')
    if (!context) throw new Error('dice canvas must expose a real WebGL context')
    // SAFETY: WebGL getParameter(VIEWPORT) returns a 4-element number sequence per spec.
    const viewport = context.getParameter(context.VIEWPORT) as ArrayLike<number>
    return {
      dpr: window.devicePixelRatio,
      clientWidth: element.clientWidth,
      clientHeight: element.clientHeight,
      bufferWidth: context.drawingBufferWidth,
      bufferHeight: context.drawingBufferHeight,
      viewport: [viewport[0] ?? 0, viewport[1] ?? 0, viewport[2] ?? 0, viewport[3] ?? 0],
    }
  })
}

function expectBufferPinnedToViewport(state: CanvasGeometryState): void {
  const pixelRatio = Math.min(state.dpr, 2)
  expect(state.bufferWidth).toBe(Math.floor(state.clientWidth * pixelRatio))
  expect(state.bufferHeight).toBe(Math.floor(state.clientHeight * pixelRatio))
  expect(state.viewport).toEqual([0, 0, state.bufferWidth, state.bufferHeight])
}

async function expectPinned(page: Page): Promise<CanvasGeometryState> {
  let last: CanvasGeometryState | null = null
  await expect
    .poll(async () => {
      last = await readGeometryState(page)
      const pixelRatio = Math.min(last.dpr, 2)
      const pinned =
        last.bufferWidth === Math.floor(last.clientWidth * pixelRatio) &&
        last.bufferHeight === Math.floor(last.clientHeight * pixelRatio) &&
        last.viewport[2] === last.bufferWidth &&
        last.viewport[3] === last.bufferHeight
      return pinned
    })
    .toBe(true)
  if (!last) throw new Error('dice canvas geometry was never readable')
  return last
}

async function gotoPlayground(page: Page): Promise<string[]> {
  const warnings: string[] = []
  page.on('console', (message) => {
    if (/WebGL warning|destination rect smaller than the viewport/.test(message.text())) {
      warnings.push(message.text())
    }
  })
  const params = new URLSearchParams({
    fixture: 'art',
    sides: '6',
    face: '1',
    pool: 'full',
    stage: 'large',
  })
  await page.goto(`/dice-playground.html?${params.toString()}`)
  const dieRoot = page.locator('[data-testid="dice-playground-canvas"] .dice-3d[data-art-ready]')
  await expect(dieRoot).toHaveAttribute('data-art-ready', 'true')
  await expect(page.getByTestId('dice-3d-fallback')).toHaveCount(0)
  return warnings
}

test.describe('dice WebGL viewport/drawing-buffer invariant (#7129)', () => {
  test.use({ deviceScaleFactor: REPORTED_FRACTIONAL_DPR })

  test('pins viewport to the drawing buffer at the reported fractional DPR, including after resize', async ({ page }) => {
    const warnings = await gotoPlayground(page)

    const mounted = await expectPinned(page)
    // The fractional-DPR context must really be in effect.
    expect(mounted.dpr).toBeGreaterThan(1.09)
    expect(mounted.dpr).toBeLessThan(1.1)
    expect(mounted.viewport).toEqual([0, 0, mounted.bufferWidth, mounted.bufferHeight])

    // Resize the die surface to 350x480 CSS px: at the reported DPR the
    // floored buffer is 381x523 while naive rounding gives a 382x524
    // viewport, so this geometry exercises the overshoot directly. The
    // playground stage is a fixed 320x320 box, so size its wrapper (the
    // ResizeObserver in Dice3D then drives the renderer through applySize).
    await page.evaluate(() => {
      const wrapper = document.querySelector<HTMLElement>('[data-testid="dice-playground-canvas"]')
      if (!wrapper) throw new Error('dice playground stage not found')
      wrapper.style.width = '350px'
      wrapper.style.height = '480px'
    })
    await expect
      .poll(async () => {
        const state = await readGeometryState(page)
        return [state.clientWidth, state.clientHeight]
      })
      .toEqual([350, 480])

    const resized = await readGeometryState(page)
    const pixelRatio = Math.min(resized.dpr, 2)
    // Precondition: this geometry really is in the rounding-overshoot zone,
    // otherwise the invariant below would pass vacuously.
    expect(Math.round(350 * pixelRatio)).toBeGreaterThan(resized.bufferWidth)
    expect(Math.round(480 * pixelRatio)).toBeGreaterThan(resized.bufferHeight)

    const pinned = await expectPinned(page)
    expect(pinned.viewport).toEqual([0, 0, pinned.bufferWidth, pinned.bufferHeight])
    expectBufferPinnedToViewport(pinned)

    expect(warnings).toEqual([])
  })
})

test('pins viewport to the drawing buffer at DPR 1', async ({ page }) => {
  const warnings = await gotoPlayground(page)
  const mounted = await expectPinned(page)
  expect(mounted.dpr).toBe(1)
  expectBufferPinnedToViewport(mounted)
  expect(warnings).toEqual([])
})
