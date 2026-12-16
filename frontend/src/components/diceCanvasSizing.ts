/**
 * Drawing-buffer sizing for the dice WebGL canvas (issue #7129).
 *
 * Three.js floors the canvas backing store (`Math.floor(css * pixelRatio)`)
 * but rounds the GL viewport (`round(css * pixelRatio)`). At a fractional
 * devicePixelRatio where the product's fractional part is >= 0.5 (for example
 * 350 CSS px at DPR 1.0909...: buffer 381, viewport 382), the viewport is
 * larger than the drawing buffer and Firefox warns "Drawing to a destination
 * rect smaller than the viewport rect" on every draw. Chromium silently
 * clamps, so the mismatch is only visible as a GL state invariant.
 *
 * The correction keeps the CSS size and the floored backing store exactly as
 * before, but asks Three for a viewport of `buffer / pixelRatio` logical
 * pixels: Three multiplies by the pixel ratio and rounds, landing precisely
 * on the buffer size. The physical viewport therefore always equals the
 * actual drawable target, at any DPR, without changing visual geometry.
 */

export interface DiceCanvasSize {
  cssWidth: number
  cssHeight: number
  pixelRatio: number
  bufferWidth: number
  bufferHeight: number
  /** Logical viewport size to hand to the renderer; rounds back to the buffer. */
  viewportWidth: number
  viewportHeight: number
}

/**
 * Minimal renderer surface the sizing lifecycle drives. Viewport/scissor are
 * optional so renderer doubles that never reach a draw (unit fakes) can omit
 * them; the real Three.js WebGLRenderer always provides both.
 */
export interface DiceCanvasRenderer {
  setPixelRatio(ratio: number): void
  setSize(width: number, height: number): void
  setViewport?(x: number, y: number, width: number, height: number): void
  setScissor?(x: number, y: number, width: number, height: number): void
}

export const MAX_DICE_PIXEL_RATIO = 2

export function resolveDiceCanvasSize(
  cssWidth: number,
  cssHeight: number,
  devicePixelRatio: number,
): DiceCanvasSize {
  const width = Math.max(1, Math.floor(cssWidth))
  const height = Math.max(1, Math.floor(cssHeight))
  const pixelRatio = Number.isFinite(devicePixelRatio) && devicePixelRatio > 0
    ? Math.min(devicePixelRatio, MAX_DICE_PIXEL_RATIO)
    : 1
  const bufferWidth = Math.max(1, Math.floor(width * pixelRatio))
  const bufferHeight = Math.max(1, Math.floor(height * pixelRatio))
  return {
    cssWidth: width,
    cssHeight: height,
    pixelRatio,
    bufferWidth,
    bufferHeight,
    viewportWidth: bufferWidth / pixelRatio,
    viewportHeight: bufferHeight / pixelRatio,
  }
}

/**
 * Apply a resolved size in Three's expected order (pixel ratio first, then
 * CSS size) and pin the viewport/scissor to the floored backing store.
 */
export function applyDiceCanvasSize(renderer: DiceCanvasRenderer, size: DiceCanvasSize): void {
  renderer.setPixelRatio(size.pixelRatio)
  renderer.setSize(size.cssWidth, size.cssHeight)
  renderer.setViewport?.(0, 0, size.viewportWidth, size.viewportHeight)
  renderer.setScissor?.(0, 0, size.viewportWidth, size.viewportHeight)
}
