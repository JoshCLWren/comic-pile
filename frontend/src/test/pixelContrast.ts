/**
 * Text contrast as a reader sees it (#8014, #8015): each visible text line
 * against the pixels actually painted behind it, whatever mix of artwork, wash,
 * gradient and surface produced them.
 */
import type { Page } from '@playwright/test'

export interface TextContrast {
  text: string
  /** Contrast against the least favourable pixel behind the text. */
  ratio: number
  /** 3 for large text and 4.5 for the rest (WCAG AA). */
  needed: number
}

const FREEZE_TRANSITIONS = '*, *::before, *::after { transition: none !important; }'
const HIDE_TEXT = `*, *::before, *::after {
  color: transparent !important; -webkit-text-fill-color: transparent !important;
  text-decoration-color: transparent !important; text-shadow: none !important;
  transition: none !important; animation-play-state: paused !important;
}`

// Keep transitions off while the hidden style is removed. Otherwise controls
// with `transition-colors` animate back from transparent, so a second reading
// in the same test can measure a half-faded color.
const RESTORE_WITHOUT_TRANSITIONS = `*, *::before, *::after {
  transition: none !important;
}`

/** Measures every enabled text line of `selector` that is on screen now. */
export async function measureTextContrast(page: Page, selector: string): Promise<TextContrast[]> {
  const lines = await page.evaluate(rootSelector => {
    const bars = Array.from(document.querySelectorAll('nav'))
      .filter(nav => getComputedStyle(nav).position === 'fixed')
    const found: { text: string; color: string; opacity: number; needed: number; box: number[] }[] = []
    for (const root of document.querySelectorAll(rootSelector)) {
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
      while (walker.nextNode()) {
        const node = walker.currentNode
        const element = node.parentElement
        const text = node.textContent?.trim()
        if (!element || !text || element.closest('[disabled], [aria-disabled="true"], .sr-only')) continue
        if (!element.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })) continue
        const style = getComputedStyle(element)
        const size = parseFloat(style.fontSize)
        const large = size >= 24 || (size >= 18.66 && Number(style.fontWeight) >= 700)
        let opacity = 1
        let [left, top, right, bottom] = [0, 0, innerWidth, innerHeight]
        for (let parent: Element | null = element; parent; parent = parent.parentElement) {
          const parentStyle = getComputedStyle(parent)
          opacity *= Number(parentStyle.opacity)
          if (parentStyle.overflow === 'visible') continue
          const clip = parent.getBoundingClientRect()
          left = Math.max(left, clip.left)
          top = Math.max(top, clip.top)
          right = Math.min(right, clip.right)
          bottom = Math.min(bottom, clip.bottom)
        }
        const range = document.createRange()
        range.selectNodeContents(node)
        for (const line of range.getClientRects()) {
          const box = [Math.max(line.left, left), Math.max(line.top, top), Math.min(line.right, right), Math.min(line.bottom, bottom)]
          if (box[2] - box[0] < 2 || box[3] - box[1] < 2) continue
          // Text scrolled partly or wholly under fixed navigation is not being read.
          if (bars.some(bar => {
            const edge = bar.getBoundingClientRect()
            return !bar.contains(element) && box[0] < edge.right && box[2] > edge.left && box[1] < edge.bottom && box[3] > edge.top
          })) continue
          found.push({ text: text.slice(0, 60), color: style.color, opacity, needed: large ? 3 : 4.5, box })
        }
      }
    }
    return found
  }, selector)

  const style = await page.addStyleTag({ content: HIDE_TEXT })
  // Let the browser paint the hidden-text state (and any in-flight cover decode)
  // before sampling the background pixels the reader actually sees.
  await page.evaluate(async () => {
    await document.fonts.ready
    await Promise.all(Array.from(document.images).map(image => image.decode().catch(() => {})))
    for (let frame = 0; frame < 4; frame += 1) {
      await new Promise<void>(resolve => requestAnimationFrame(() => resolve()))
    }
  })
  const screenshot = await page.screenshot({ scale: 'css' }).finally(() =>
    style.evaluate((element, freeze) => {
      // Restore the ink before re-enabling transitions. Otherwise the audit starts
      // a fade from transparent, and the next reading samples its own animation.
      element.textContent = freeze
      document.documentElement.getBoundingClientRect()
      element.parentNode?.removeChild(element)
    }, FREEZE_TRANSITIONS),
  )

  return page.evaluate(async ({ measured, png }) => {
    const bytes = Uint8Array.from(atob(png), character => character.charCodeAt(0))
    const image = await createImageBitmap(new Blob([bytes], { type: 'image/png' }))
    const context = new OffscreenCanvas(image.width, image.height).getContext('2d', { willReadFrequently: true })
    const swatch = new OffscreenCanvas(1, 1).getContext('2d', { willReadFrequently: true })
    if (!context || !swatch) throw new Error('No 2D canvas to read pixels with')
    context.drawImage(image, 0, 0)
    const luminance = (rgb: number[]) => {
      const [r, g, b] = rgb.map(channel => {
        const value = channel / 255
        return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4
      })
      return 0.2126 * r + 0.7152 * g + 0.0722 * b
    }
    return measured.map(({ text, color, opacity, needed, box }) => {
      swatch.clearRect(0, 0, 1, 1)
      swatch.fillStyle = color
      swatch.fillRect(0, 0, 1, 1)
      const [r, g, b, a] = swatch.getImageData(0, 0, 1, 1).data
      const alpha = (a / 255) * opacity
      const [x, y] = [Math.floor(box[0]), Math.floor(box[1])]
      const { data } = context.getImageData(x, y, Math.ceil(box[2]) - x, Math.ceil(box[3]) - y)
      let ratio = 21
      for (let index = 0; index < data.length; index += 4) {
        const behind = [data[index], data[index + 1], data[index + 2]]
        const ink = [r, g, b].map((channel, at) => channel * alpha + behind[at] * (1 - alpha))
        const [light, dark] = [luminance(ink), luminance(behind)].sort((one, two) => two - one)
        ratio = Math.min(ratio, (light + 0.05) / (dark + 0.05))
      }
      return { text, ratio: Math.round(ratio * 100) / 100, needed }
    })
  }, { measured: lines, png: screenshot.toString('base64') })
}

/** The lines a reader would struggle with, worst first. */
export function hardToRead(lines: readonly TextContrast[]): TextContrast[] {
  return lines.filter(line => line.ratio < line.needed).sort((one, two) => one.ratio - two.ratio)
}
