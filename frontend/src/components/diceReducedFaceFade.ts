/**
 * Keep the already-presented die as an inert picture while the real die shows
 * the winner. Artwork remains browser images: never sample provider pixels.
 */
export function crossfadeReducedFace(canvas: HTMLCanvasElement, art: HTMLDivElement | undefined) {
  const host = canvas.parentElement
  if (!host) return
  host.querySelector(':scope > .dice-face-before')?.remove()
  const before = document.createElement('div')
  before.className = 'dice-face-before'
  before.setAttribute('aria-hidden', 'true')
  const picture = document.createElement('canvas')
  picture.width = canvas.width
  picture.height = canvas.height
  picture.style.cssText = canvas.style.cssText
  const context = picture.getContext('2d')
  if (!context || !canvas.width || !canvas.height) return
  context.drawImage(canvas, 0, 0)
  before.append(picture)
  if (art) {
    const layer = art.cloneNode(true)
    if (layer instanceof HTMLElement) {
      layer.className = ''
      // The snapshot is a paint-only copy. Never impersonate a real result or
      // face for live DOM lookups (e.g. the subsequent result-cover handoff).
      for (const el of [layer, ...layer.querySelectorAll('*')]) {
        for (const attr of el.getAttributeNames()) {
          if (attr === 'id' || attr.startsWith('data-')) el.removeAttribute(attr)
        }
      }
      before.append(layer)
    }
  }
  before.addEventListener('animationend', () => before.remove(), { once: true })
  before.addEventListener('animationcancel', () => before.remove(), { once: true })
  host.append(before)
}
